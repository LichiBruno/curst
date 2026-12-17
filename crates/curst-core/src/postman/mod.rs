//! Postman collections: an exported collection, with its environments,
//! or one fetched from the Postman API by its link, becomes a collection
//!
//! a collection is untrusted input: its size and nesting are capped, its
//! scripts never run, and values in it that look like credentials never
//! reach curst: a secret with no value takes their place

mod convert;
pub mod link;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde_json::Value;

pub use convert::convert;
pub use link::Link;

use crate::http::{Cancel, HttpExecutor, RedirectRule};
use crate::model::{KeyValue, Request};
use crate::store::bundle::{self, Bundle, Converted};
use crate::store::{CollectionDir, Library, StoreError};

/// the global secret variable that holds the Postman API key
pub const API_KEY_VARIABLE: &str = "postman_api_key";

/// the host of the Postman API
pub const API_ORIGIN: &str = "https://api.postman.com";

/// whether a value is a Postman collection of version 2.0 or 2.1
#[must_use]
pub fn is_collection(value: &Value) -> bool {
    value
        .get("info")
        .and_then(|i| i.get("schema"))
        .and_then(Value::as_str)
        .is_some_and(|schema| {
            schema.contains("getpostman.com/json/collection/v2.0")
                || schema.contains("getpostman.com/json/collection/v2.1")
        })
}

/// whether a value is a Postman collection of version 1, which curst does
/// not read
fn is_v1(value: &Value) -> bool {
    value.get("info").is_none() && value.get("requests").is_some() && value.get("order").is_some()
}

/// whether a value is an exported Postman environment
#[must_use]
pub fn is_environment(value: &Value) -> bool {
    let values = value.get("values").is_some_and(Value::is_array);
    let scope = value.get("_postman_variable_scope").and_then(Value::as_str);

    values
        && (scope == Some("environment")
            || (value.get("name").is_some() && value.get("info").is_none()))
}

/// the JSON at `path`, refused when too large before it is read
fn read_json(path: &Path) -> Result<Value, StoreError> {
    let text = crate::openapi::read_file(path)?;

    serde_json::from_str(&text).map_err(|e| StoreError::parse(path, e.to_string()))
}

/// the `.json` files right inside `dir`, in name order
fn json_files(dir: &Path) -> Result<Vec<PathBuf>, StoreError> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| StoreError::io(dir, e))?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();

    files.sort();

    Ok(files)
}

/// whether `path` is a Postman export: a collection file, or a folder
/// holding one
#[must_use]
pub fn looks_like_postman(path: &Path) -> bool {
    let is_collection_file = |file: &Path| {
        file.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && read_json(file).is_ok_and(|v| is_collection(&v) || is_v1(&v))
    };

    if path.is_dir() {
        return json_files(path).is_ok_and(|files| files.iter().any(|f| is_collection_file(f)));
    }

    path.is_file() && is_collection_file(path)
}

/// the Postman collection at `path`, with the environments in `envs`: a
/// collection file, or a folder holding one collection and its
/// environments
///
/// # Errors
/// when a file cannot be read, is not what it should be, or a folder holds
/// no collection or several
pub fn read(path: &Path, envs: &[PathBuf]) -> Result<Converted, StoreError> {
    let invalid = |message: String| StoreError::Invalid(message);
    let mut environments = Vec::new();

    for env in envs {
        let value = read_json(env)?;

        if !is_environment(&value) {
            return Err(invalid(format!(
                "{} is not a Postman environment",
                env.display()
            )));
        }

        environments.push(value);
    }

    let collection = if path.is_dir() {
        let mut collections = Vec::new();

        for file in json_files(path)? {
            let Ok(value) = read_json(&file) else {
                continue;
            };

            if is_collection(&value) || is_v1(&value) {
                collections.push((file, value));
            } else if is_environment(&value) {
                environments.push(value);
            }
        }

        match collections.len() {
            0 => {
                return Err(invalid(format!(
                    "no Postman collection is in {}",
                    path.display()
                )));
            }
            1 => collections.remove(0).1,
            _ => {
                let names: Vec<String> = collections
                    .iter()
                    .map(|(file, _)| file.display().to_string())
                    .collect();

                return Err(invalid(format!(
                    "{} holds several Postman collections; import one file:\n  {}",
                    path.display(),
                    names.join("\n  ")
                )));
            }
        }
    } else {
        read_json(path)?
    };

    convert(&collection, &environments).map_err(|message| StoreError::parse(path, message))
}

/// an item's id without the owner part a link gives it: `123-uuid` is
/// `uuid`
fn bare_id(id: &str) -> &str {
    match id.split_once('-') {
        Some((owner, rest)) if owner.bytes().all(|b| b.is_ascii_digit()) && link::is_uuid(rest) => {
            rest
        }
        _ => id,
    }
}

fn has_id(item: &Value, id: &str) -> bool {
    ["id", "uid", "_postman_id"].iter().any(|key| {
        item.get(*key)
            .and_then(Value::as_str)
            .is_some_and(|own| own == id || bare_id(own) == id)
    })
}

/// whether an auth says anything of its own, rather than inheriting
fn own_auth(item: &Value) -> Option<&Value> {
    item.get("auth")
        .filter(|a| !a.is_null() && a.get("type").and_then(Value::as_str) != Some("inherit"))
}

/// the item with id `id` under `items`, and the auth it inherits
fn find<'a>(
    items: &'a [Value],
    id: &str,
    above: Option<&'a Value>,
) -> Option<(&'a Value, Option<&'a Value>)> {
    for item in items {
        if has_id(item, id) {
            return Some((item, above));
        }

        if let Some(children) = item.get("item").and_then(Value::as_array) {
            let inherited = own_auth(item).or(above);

            if let Some(found) = find(children, id, inherited) {
                return Some(found);
            }
        }
    }

    None
}

/// the part of a collection one folder or request makes: a folder's
/// contents, or a request on its own, in a collection named after it, with
/// the auth it inherited set on that collection
///
/// # Errors
/// when nothing in the collection has that id
pub fn select(root: &Value, id: &str) -> Result<Value, String> {
    let id = bare_id(id.trim());
    let items = root
        .get("item")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let (item, above) = find(items, id, own_auth(root))
        .ok_or_else(|| format!("the collection has no folder or request {id}"))?;
    let mut selected = root.clone();
    let name = item.get("name").cloned().unwrap_or(Value::Null);
    let (children, auth) = match item.get("item") {
        Some(children) => (children.clone(), own_auth(item).or(above)),
        None => (Value::Array(vec![item.clone()]), above),
    };

    selected["item"] = children;
    selected["auth"] = auth.cloned().unwrap_or(Value::Null);

    if !name.is_null() {
        selected["info"]["name"] = name;
    }

    if let Some(map) = selected.as_object_mut() {
        map.remove("event");
    }

    Ok(selected)
}

/// a collection the Postman API answered with, or the part of it `only`
/// names, converted
///
/// # Errors
/// when the answer is not a collection, or `only` names nothing in it
pub fn from_api(body: &str, only: Option<&str>) -> Result<Converted, String> {
    if body.len() > crate::openapi::MAX_BYTES {
        return Err(format!(
            "the collection is larger than {} MB",
            crate::openapi::MAX_BYTES / 1024 / 1024
        ));
    }

    let value: Value =
        serde_json::from_str(body).map_err(|e| format!("Postman did not answer with JSON: {e}"))?;
    let root = value.get("collection").unwrap_or(&value);

    match only {
        Some(id) => convert(&select(root, id)?, &[]),
        None => convert(root, &[]),
    }
}

/// fetches the collection a link names, `headers` carrying the API key
/// when it needs one; redirects never leave the Postman API
///
/// # Errors
/// when it cannot be fetched or is not a collection
pub fn fetch(
    executor: &dyn HttpExecutor,
    link: &Link,
    headers: &[KeyValue],
    cancel: &Cancel,
) -> Result<Converted, String> {
    let mut all = vec![KeyValue::new("Accept", "application/json")];

    all.extend(headers.iter().cloned());

    let request = Request {
        url: link.url.clone(),
        headers: all,
        ..Request::default()
    };
    let origin = crate::url::origin(API_ORIGIN).into_iter().collect();
    let response = executor
        .execute(&request, cancel, &RedirectRule::Within(origin))
        .map_err(|e| e.to_string())?;

    match response.status {
        200..=299 => {}
        401 => return Err("Postman refused the API key; check postman_api_key".into()),
        403 | 404 => {
            return Err(format!(
                "Postman has no collection {} that this key can read; fork it into your workspace first",
                link.collection
            ));
        }
        429 => return Err("Postman says too many requests; try again in a minute".into()),
        _ => return Err(format!("Postman answered {}", response.status_line)),
    }

    if response.body.is_truncated() {
        return Err("the collection is too large to read".into());
    }

    from_api(
        &String::from_utf8_lossy(response.body.preview()),
        link.only.as_deref(),
    )
}

impl Library {
    /// makes a new collection from a converted Postman collection; nothing
    /// is left behind when it fails
    ///
    /// # Errors
    /// when the collection cannot be written
    pub fn import_postman(
        &self,
        converted: Converted,
    ) -> Result<(CollectionDir, Bundle), StoreError> {
        self.import_with(converted.bundle, bundle::fill)
    }
}
