//! a Postman collection as a curst collection: folders and requests in
//! their order, auth where Postman puts it, variables and environments.
//! values that look like credentials are dropped, and a secret with no
//! value takes their place, asked for after the import

use std::collections::BTreeSet;

use serde_json::Value;

use crate::model::{Auth, Body, KeyPlace, KeyValue, Method, Request, Variable};
use crate::secrets::detect;
use crate::store::bundle::{Bundle, BundleItem, Converted};
use crate::vars::VarName;

/// requests past this many are left out
const MAX_REQUESTS: usize = 5000;

/// folders nested deeper than this are refused
const MAX_DEPTH: usize = 32;

/// Postman's dynamic variables that curst has under another name
const DYNAMIC: [(&str, &str); 5] = [
    ("$guid", "$uuid"),
    ("$randomUUID", "$uuid"),
    ("$timestamp", "$timestamp"),
    ("$isoTimestamp", "$iso_timestamp"),
    ("$randomInt", "$random_int"),
];

/// auth types curst cannot send
const UNSUPPORTED_AUTH: [&str; 8] = [
    "digest", "awsv4", "hawk", "ntlm", "edgegrid", "akamai", "jwt", "asap",
];

/// a value as text: a string as it is, anything else as JSON
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn str_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn disabled(value: &Value) -> bool {
    value.get("disabled").and_then(Value::as_bool) == Some(true)
}

/// what is built while the collection is read
#[derive(Default)]
struct Building {
    variables: Vec<Variable>,
    warnings: Vec<String>,
    credentials: Vec<String>,

    /// Postman names curst cannot hold, and the names they became
    renames: Vec<(String, VarName)>,

    /// dynamic variables curst does not have
    unknown_dynamic: BTreeSet<String>,
    scripts: usize,
    requests: usize,
    folders: usize,
}

impl Building {
    fn warn(&mut self, warning: String) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// the name curst uses for a Postman variable, renamed once when it
    /// holds characters a name cannot
    fn name(&mut self, postman: &str) -> VarName {
        if let Some(name) = VarName::new(postman) {
            return name;
        }

        if let Some((_, name)) = self.renames.iter().find(|(old, _)| old == postman) {
            return name.clone();
        }

        let name = VarName::from_hint(postman);

        self.warn(format!("the variable {postman:?} is named {name} in curst"));
        self.renames.push((postman.to_owned(), name.clone()));

        name
    }

    /// `text` with its `{{templates}}` in curst's names: renamed variables
    /// and Postman's dynamic variables
    fn template(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;

        while let Some(start) = rest.find("{{") {
            let Some(end) = rest[start + 2..].find("}}") else {
                break;
            };
            let inner = &rest[start + 2..start + 2 + end];
            let name = inner.trim();

            out.push_str(&rest[..start]);

            let renamed = if name.starts_with('$') {
                if let Some((_, curst)) = DYNAMIC.iter().find(|(postman, _)| *postman == name) {
                    (*curst).to_owned()
                } else {
                    self.unknown_dynamic.insert(name.to_owned());

                    inner.to_owned()
                }
            } else if !name.is_empty() && VarName::new(name).is_none() {
                self.name(name).to_string()
            } else {
                inner.to_owned()
            };

            out.push_str("{{");
            out.push_str(&renamed);
            out.push_str("}}");
            rest = &rest[start + 2 + end + 2..];
        }

        out.push_str(rest);

        out
    }

    /// a secret variable to hold a credential named after `hint`; a name
    /// already used by a plain variable gets a number
    fn secret(&mut self, hint: &str) -> VarName {
        let base = VarName::from_hint(hint);
        let free = |name: &VarName, variables: &[Variable]| {
            variables
                .iter()
                .find(|v| v.name == *name)
                .is_none_or(|v| v.secret)
        };
        let name = std::iter::once(base.clone())
            .chain((2..1000).filter_map(|n| VarName::new(&format!("{base}_{n}"))))
            .find(|name| free(name, &self.variables))
            .unwrap_or(base);

        if !self.variables.iter().any(|v| v.name == name) {
            self.variables.push(Variable::secret(name.clone()));
        }

        name
    }

    /// takes the credentials out of `request`, each replaced by a secret
    fn without_credentials(&mut self, request: &mut Request, place: &str) {
        let taken = detect::take_credentials(request, |hint, _| Some(self.secret(hint)));

        for taken in taken {
            self.credentials.push(format!(
                "{place}: {}, {}",
                taken.hint,
                taken.reason.describe()
            ));
        }
    }

    /// the variables of a collection or an environment: those named as
    /// secrets, or holding what looks like one, keep their name only
    fn variables(&mut self, values: &[Value], place: &str, enabled_key: bool) -> Vec<Variable> {
        let mut out: Vec<Variable> = Vec::new();

        for value in values {
            let Some(key) = str_of(value, "key").filter(|k| !k.trim().is_empty()) else {
                continue;
            };
            let name = self.name(key);
            let raw = value.get("value").map_or_else(String::new, text);
            let enabled = if enabled_key {
                value.get("enabled").and_then(Value::as_bool) != Some(false)
            } else {
                !disabled(value)
            };
            let marked = str_of(value, "type") == Some("secret");
            let reason = detect::check_pair(key, &raw, false)
                .or_else(|| detect::check_pair(name.as_str(), &raw, false));
            let mut variable = if marked || reason.is_some() {
                if !raw.is_empty() {
                    let why = reason.map_or_else(
                        || "marked secret in Postman".to_owned(),
                        detect::Reason::describe,
                    );

                    self.credentials
                        .push(format!("{place} variable {key}: {why}"));
                }

                Variable::secret(name)
            } else {
                Variable::new(name, self.template(&raw))
            };

            variable.enabled = enabled;
            out.retain(|v| v.name != variable.name);
            out.push(variable);
        }

        out
    }

    /// a Postman auth object, `None` when there is none, which inherits
    fn auth(&mut self, auth: Option<&Value>, place: &str) -> Auth {
        let Some(auth) = auth.filter(|a| !a.is_null()) else {
            return Auth::Inherit;
        };
        let kind = str_of(auth, "type").unwrap_or("inherit");
        let mut param = |key: &str| {
            let value = params(auth, kind, key).unwrap_or_default();

            self.template(&value)
        };

        match kind {
            "inherit" => Auth::Inherit,
            "noauth" => Auth::None,
            "basic" => Auth::Basic {
                username: param("username"),
                password: param("password"),
            },
            "bearer" => Auth::Bearer {
                token: param("token"),
            },
            "apikey" => {
                let name = param("key");
                let value = param("value");
                let place = if params(auth, kind, "in").as_deref() == Some("query") {
                    KeyPlace::Query
                } else {
                    KeyPlace::Header
                };

                Auth::ApiKey {
                    name: if name.is_empty() {
                        "X-API-Key".into()
                    } else {
                        name
                    },
                    value,
                    place,
                }
            }
            "oauth2" => {
                let token = self.secret("access_token");

                self.warn(format!(
                    "{place} uses OAuth 2.0: curst sends {{{{{token}}}}} as a bearer token; get one and set it"
                ));

                Auth::Bearer {
                    token: format!("{{{{{token}}}}}"),
                }
            }
            other => {
                let known = UNSUPPORTED_AUTH.contains(&other);
                let what = if known {
                    other
                } else {
                    "an auth type curst does not know"
                };

                self.warn(format!(
                    "{place} uses {what}, which curst cannot send; it has no auth"
                ));

                Auth::None
            }
        }
    }

    /// an auth that is not a request's own, with its credentials taken out
    fn shared_auth(&mut self, auth: Option<&Value>, place: &str) -> Auth {
        let mut request = Request {
            auth: self.auth(auth, place),
            ..Request::default()
        };

        self.without_credentials(&mut request, place);

        request.auth
    }

    fn scripts(&mut self, holder: &Value) {
        let has_script = |event: &Value| {
            event
                .get("script")
                .and_then(|s| s.get("exec"))
                .is_some_and(|exec| match exec {
                    Value::Array(lines) => lines
                        .iter()
                        .any(|l| l.as_str().is_some_and(|l| !l.trim().is_empty())),
                    Value::String(text) => !text.trim().is_empty(),
                    _ => false,
                })
        };

        self.scripts += list(holder, "event").filter(|e| has_script(e)).count();
    }
}

/// an auth parameter: v2.1 keeps them as `[{key, value}]`, v2.0 as an
/// object
fn params(auth: &Value, kind: &str, key: &str) -> Option<String> {
    match auth.get(kind)? {
        Value::Array(entries) => entries
            .iter()
            .find(|e| str_of(e, "key") == Some(key))
            .and_then(|e| e.get("value"))
            .map(text),
        Value::Object(map) => map.get(key).map(text),
        _ => None,
    }
}

/// a URL with its `:name` path segments as `{{name}}`
fn path_variables(url: &str, building: &mut Building) -> String {
    let (prefix, path) = match url.find("://") {
        Some(at) => {
            let after = at + 3;

            match url[after..].find('/') {
                Some(slash) => url.split_at(after + slash),
                None => (url, ""),
            }
        }
        None => ("", url),
    };
    let segments: Vec<String> = path
        .split('/')
        .map(|segment| match segment.strip_prefix(':') {
            Some(name) if !name.is_empty() => format!("{{{{{}}}}}", building.name(name)),
            _ => segment.to_owned(),
        })
        .collect();

    format!("{prefix}{}", segments.join("/"))
}

/// the URL without its query, and the query as parameters
fn url(request: &Value, building: &mut Building) -> (String, Vec<KeyValue>) {
    let url = request.get("url").unwrap_or(&Value::Null);
    let raw = match url {
        Value::String(raw) => raw.clone(),
        Value::Object(_) => str_of(url, "raw").map_or_else(|| assembled(url), ToOwned::to_owned),
        _ => String::new(),
    };
    let without_fragment = raw.split('#').next().unwrap_or_default();
    let (base, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));
    let params: Vec<KeyValue> = if url.get("query").is_some() {
        list(url, "query")
            .filter_map(|q| {
                let name = str_of(q, "key")?;

                Some(KeyValue {
                    name: building.template(name),
                    value: building.template(&q.get("value").map_or_else(String::new, text)),
                    enabled: !disabled(q),
                })
            })
            .collect()
    } else {
        query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));

                KeyValue::new(building.template(name), building.template(value))
            })
            .collect()
    };

    for variable in list(url, "variable") {
        let Some(key) = str_of(variable, "key") else {
            continue;
        };
        let name = building.name(key);

        if !building.variables.iter().any(|v| v.name == name) {
            let value = variable.get("value").map_or_else(String::new, text);
            let value = building.template(&value);

            building.variables.push(Variable::new(name, value));
        }
    }

    let base = building.template(base);

    (path_variables(&base, building), params)
}

/// a URL put together from its parts, for a collection without `raw`
fn assembled(url: &Value) -> String {
    let join = |key: &str, by: &str| match url.get(key) {
        Some(Value::Array(parts)) => parts.iter().map(text).collect::<Vec<_>>().join(by),
        Some(value) => text(value),
        None => String::new(),
    };
    let protocol = str_of(url, "protocol").map_or_else(String::new, |p| format!("{p}://"));
    let port = str_of(url, "port").map_or_else(String::new, |p| format!(":{p}"));
    let path = join("path", "/");
    let path = if path.is_empty() {
        path
    } else {
        format!("/{path}")
    };

    format!("{protocol}{}{port}{path}", join("host", "."))
}

fn headers(request: &Value, building: &mut Building) -> Vec<KeyValue> {
    match request.get("header") {
        Some(Value::Array(headers)) => headers
            .iter()
            .filter_map(|h| {
                let name = str_of(h, "key")?;

                Some(KeyValue {
                    name: building.template(name),
                    value: building.template(&h.get("value").map_or_else(String::new, text)),
                    enabled: !disabled(h),
                })
            })
            .collect(),
        // v2.0 allows them as one block of `Name: value` lines
        Some(Value::String(block)) => block
            .lines()
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| {
                KeyValue::new(
                    building.template(name.trim()),
                    building.template(value.trim()),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn form(fields: &Value, building: &mut Building, label: &str) -> Vec<KeyValue> {
    let mut files = 0;
    let fields = fields
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| {
            let file = str_of(f, "type") == Some("file");

            files += usize::from(file);

            !file
        })
        .filter_map(|f| {
            let name = str_of(f, "key")?;

            Some(KeyValue {
                name: building.template(name),
                value: building.template(&f.get("value").map_or_else(String::new, text)),
                enabled: !disabled(f),
            })
        })
        .collect();

    if files > 0 {
        building.warn(format!(
            "{label}: file fields are left out, as curst cannot attach files yet"
        ));
    }

    fields
}

fn body(request: &Value, headers: &[KeyValue], building: &mut Building, label: &str) -> Body {
    let Some(body) = request.get("body").filter(|b| !b.is_null() && !disabled(b)) else {
        return Body::None;
    };
    let content_type = headers
        .iter()
        .find(|h| h.enabled && h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.clone());

    match str_of(body, "mode").unwrap_or("raw") {
        "raw" => {
            let raw = building.template(str_of(body, "raw").unwrap_or_default());
            let language = body
                .get("options")
                .and_then(|o| o.get("raw"))
                .and_then(|r| str_of(r, "language"));
            let json_type = content_type
                .as_deref()
                .is_some_and(|t| t.to_ascii_lowercase().contains("json"));

            if raw.is_empty() {
                Body::None
            } else if language == Some("json") || json_type {
                Body::Json(raw)
            } else {
                let content_type = content_type.unwrap_or_else(|| {
                    match language {
                        Some("xml") => "application/xml",
                        Some("html") => "text/html",
                        Some("javascript") => "application/javascript",
                        _ => "text/plain",
                    }
                    .to_owned()
                });

                Body::Text {
                    content_type,
                    text: raw,
                }
            }
        }
        "urlencoded" => Body::Form(form(
            body.get("urlencoded").unwrap_or(&Value::Null),
            building,
            label,
        )),
        "formdata" => Body::Form(form(
            body.get("formdata").unwrap_or(&Value::Null),
            building,
            label,
        )),
        "graphql" => {
            let graphql = body.get("graphql").unwrap_or(&Value::Null);
            let query = building.template(str_of(graphql, "query").unwrap_or_default());
            let variables = match graphql.get("variables") {
                Some(Value::String(text)) if !text.trim().is_empty() => {
                    let text = building.template(text);

                    serde_json::from_str(&text).unwrap_or(Value::String(text))
                }
                Some(Value::String(_)) | None => Value::Null,
                Some(other) => other.clone(),
            };
            let mut payload = serde_json::json!({ "query": query });

            if !variables.is_null() {
                payload["variables"] = variables;
            }

            Body::Json(serde_json::to_string_pretty(&payload).unwrap_or_default())
        }
        "file" => {
            building.warn(format!(
                "{label}: its body is a file, which curst cannot send yet"
            ));

            Body::None
        }
        _ => Body::None,
    }
}

/// one Postman request as a curst request
fn request(item: &Value, building: &mut Building, place: &str) -> (String, Request) {
    let request = match item.get("request") {
        Some(Value::String(url)) => &serde_json::json!({ "url": url }),
        Some(request) => request,
        None => &Value::Null,
    };
    let method_text = str_of(request, "method").unwrap_or("GET");
    let method = method_text.parse().unwrap_or_else(|_| {
        building.warn(format!(
            "{place}: curst has no {method_text} method; it is sent as GET"
        ));

        Method::Get
    });
    let (url, params) = url(request, building);
    let name = str_of(item, "name")
        .filter(|n| !n.trim().is_empty())
        .map_or_else(
            || format!("{} {url}", method.as_str()),
            |n| n.trim().to_owned(),
        );
    let label = format!("{place}{name}");
    let headers = headers(request, building);
    let body = body(request, &headers, building, &label);
    let auth = building.auth(request.get("auth"), &label);
    let mut request = Request {
        method,
        url,
        params,
        headers,
        body,
        auth,
    };

    building.scripts(item);
    building.without_credentials(&mut request, &label);

    (name, request)
}

fn items(
    list: &[Value],
    building: &mut Building,
    place: &str,
    depth: usize,
) -> Result<Vec<BundleItem>, String> {
    if depth > MAX_DEPTH {
        return Err(format!("folders are nested more than {MAX_DEPTH} deep"));
    }

    let mut out = Vec::new();

    for item in list {
        if let Some(children) = item.get("item").and_then(Value::as_array) {
            let name = str_of(item, "name")
                .filter(|n| !n.trim().is_empty())
                .unwrap_or("Folder")
                .trim()
                .to_owned();
            let inner = format!("{place}{name} › ");
            let auth = building.shared_auth(item.get("auth"), &format!("{place}{name}"));

            building.folders += 1;
            building.scripts(item);

            out.push(BundleItem::Folder {
                items: items(children, building, &inner, depth + 1)?,
                name,
                auth,
            });

            continue;
        }

        if building.requests == MAX_REQUESTS {
            building.warn(format!(
                "only the first {MAX_REQUESTS} requests were imported"
            ));

            break;
        }

        building.requests += 1;

        let (name, request) = request(item, building, place);

        out.push(BundleItem::Request {
            name,
            request,
            spec: None,
        });
    }

    Ok(out)
}

/// a Postman collection, with the environments that go with it, as a
/// curst collection
///
/// # Errors
/// when it is not a Postman collection of version 2.0 or 2.1, or it is
/// nested too deep
pub fn convert(root: &Value, environments: &[Value]) -> Result<Converted, String> {
    if !super::is_collection(root) {
        return Err(if super::is_v1(root) {
            "this is a Postman collection of version 1; export it again from Postman as version 2.1"
                .into()
        } else {
            "not a Postman collection".into()
        });
    }

    let mut building = Building::default();
    let info = root.get("info").unwrap_or(&Value::Null);
    let name = str_of(info, "name")
        .filter(|n| !n.trim().is_empty())
        .unwrap_or("Imported collection")
        .trim()
        .to_owned();
    let variables: Vec<Value> = list(root, "variable").cloned().collect();
    let mut collection_variables = building.variables(&variables, "the collection", false);

    // a request's credentials become secrets of the collection, after the
    // variables it already has
    building.variables.append(&mut collection_variables);

    let auth = building.shared_auth(root.get("auth"), "the collection");

    building.scripts(root);

    let children: Vec<Value> = list(root, "item").cloned().collect();
    let items = items(&children, &mut building, "", 0)?;
    let mut environments_read = Vec::new();

    for environment in environments {
        let env_name = str_of(environment, "name")
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("Environment")
            .trim()
            .to_owned();
        let values: Vec<Value> = list(environment, "values").cloned().collect();
        let place = format!("the {env_name} environment");
        let variables = building.variables(&values, &place, true);

        environments_read.push((env_name, variables));
    }

    if building.scripts > 0 {
        let scripts = building.scripts;

        building.warn(format!(
            "{scripts} pre-request and test scripts were left out, as curst does not run scripts"
        ));
    }

    if !building.unknown_dynamic.is_empty() {
        let names: Vec<String> = building.unknown_dynamic.iter().cloned().collect();

        building.warn(format!(
            "curst has no {}; set these to values of your own",
            names.join(", ")
        ));
    }

    let mut secrets: Vec<String> = Vec::new();

    for variable in building
        .variables
        .iter()
        .chain(environments_read.iter().flat_map(|(_, v)| v))
        .filter(|v| v.secret)
    {
        if !secrets.iter().any(|s| s == variable.name.as_str()) {
            secrets.push(variable.name.to_string());
        }
    }

    Ok(Converted {
        bundle: Bundle {
            name,
            variables: building.variables,
            environments: environments_read,
            items,
            auth,
            workflows: Vec::new(),
            warnings: building.warnings,
        },
        requests: building.requests,
        folders: building.folders,
        secrets,
        credentials: building.credentials,
    })
}
