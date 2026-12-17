//! links to Postman collections: a collection's link or id, read as the
//! Postman API URL to fetch it from, and an optional folder or request in
//! it to import alone

/// a collection to fetch from the Postman API
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// the collection's id, as the link gave it
    pub collection: String,

    /// the API URL it is fetched from
    pub url: String,

    /// whether the fetch needs the API key; a link with an access key
    /// does not
    pub needs_key: bool,

    /// the folder or request to import alone, by id
    pub only: Option<String>,
}

/// whether `text` is a UUID, as Postman ids are
#[must_use]
pub fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// whether `text` is a Postman id: a UUID, or an owner and a UUID
fn is_id(text: &str) -> bool {
    is_uuid(text)
        || text.split_once('-').is_some_and(|(owner, rest)| {
            !owner.is_empty() && owner.bytes().all(|b| b.is_ascii_digit()) && is_uuid(rest)
        })
}

fn is_postman_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();

    ["postman.com", "postman.co"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

/// what one word of the input names
enum Part {
    /// a collection, and the URL to fetch it from when the link gave one
    Collection { id: String, url: Option<String> },

    /// a folder or a request
    Item(String),
}

fn slug_error(kind: &str) -> String {
    format!("this {kind} link has no id; copy the {kind}'s id from its Info panel in Postman")
}

/// one word: a Postman URL or a bare id; `None` when it is neither
fn part(word: &str) -> Option<Result<Part, String>> {
    if is_id(word) {
        return Some(Ok(Part::Collection {
            id: word.to_owned(),
            url: None,
        }));
    }

    let lower = word.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();

    if !is_postman_host(host) {
        return None;
    }

    // the original case, as ids and access keys keep theirs
    let rest = &word[word.len() - rest.len()..];
    let (path, query) = rest[host.len()..]
        .split('#')
        .next()
        .unwrap_or_default()
        .split_once('?')
        .unwrap_or((&rest[host.len()..], ""));
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

    if host.eq_ignore_ascii_case("api.postman.com")
        || host.eq_ignore_ascii_case("api.getpostman.com")
    {
        return Some(match segments.as_slice() {
            ["collections", id, ..] => Ok(Part::Collection {
                id: (*id).to_owned(),
                url: Some(if query.is_empty() {
                    format!("{}/collections/{id}", super::API_ORIGIN)
                } else {
                    format!("{}/collections/{id}?{query}", super::API_ORIGIN)
                }),
            }),
            _ => Err("this Postman API link does not name a collection".into()),
        });
    }

    for (i, segment) in segments.iter().enumerate() {
        let kind = match segment.to_ascii_lowercase().as_str() {
            "collection" | "collections" => "collection",
            "folder" => "folder",
            "request" | "example" => "request",
            _ => continue,
        };
        let id = segments.get(i + 1).copied().unwrap_or_default();

        if !is_id(id) {
            return Some(Err(slug_error(kind)));
        }

        return Some(Ok(if kind == "collection" {
            Part::Collection {
                id: id.to_owned(),
                url: None,
            }
        } else {
            Part::Item(id.to_owned())
        }));
    }

    Some(Err(
        "this Postman link does not name a collection, folder or request".into(),
    ))
}

/// the collection `input` names: its link or id, then optionally a folder
/// or request link or id in it, apart by spaces. `None` when the input is
/// not a Postman link or id at all, so it can be read as a path
///
/// # Errors
/// when it is a Postman link curst cannot fetch from
#[must_use]
pub fn parse(input: &str) -> Option<Result<Link, String>> {
    let words: Vec<&str> = input.split_whitespace().collect();
    let first = part(words.first()?)?;

    Some(first.and_then(|first| {
        let Part::Collection { id, url } = first else {
            return Err(
                "a folder or request link needs its collection's link or id before it".into(),
            );
        };
        let only = match words.get(1..).unwrap_or_default() {
            [] => None,
            [word] => match part(word) {
                Some(Ok(
                    Part::Item(item)
                    | Part::Collection {
                        id: item,
                        url: None,
                    },
                )) => Some(item),
                Some(Err(message)) => return Err(message),
                _ => return Err(format!("{word} is not a folder or request in Postman")),
            },
            _ => return Err("give a collection, then at most one folder or request".into()),
        };
        let needs_key = !url.as_deref().is_some_and(|u| u.contains("access_key="));
        let url = url.unwrap_or_else(|| format!("{}/collections/{id}", super::API_ORIGIN));

        Ok(Link {
            collection: id,
            url,
            needs_key,
            only,
        })
    }))
}
