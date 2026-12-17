use std::path::PathBuf;

use serde_json::Value;

use super::*;
use crate::model::{Auth, Body, KeyPlace, KeyValue, Method, Request};
use crate::store::CollectionStore;
use crate::store::bundle::BundleItem;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/postman/fixtures")
        .join(name)
}

fn json(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixture(name)).unwrap()).unwrap()
}

fn shop() -> Converted {
    convert(
        &json("shop.postman_collection.json"),
        &[json("shop.postman_environment.json")],
    )
    .unwrap()
}

/// every request with the names of its folders, `a › b › name`
fn requests(items: &[BundleItem], path: &str, out: &mut Vec<(String, Request)>) {
    for item in items {
        match item {
            BundleItem::Folder { name, items, .. } => {
                requests(items, &format!("{path}{name} › "), out);
            }
            BundleItem::Request { name, request, .. } => {
                out.push((format!("{path}{name}"), request.clone()));
            }
        }
    }
}

fn request(converted: &Converted, path: &str) -> Request {
    let mut all = Vec::new();

    requests(&converted.bundle.items, "", &mut all);

    all.into_iter()
        .find(|(p, _)| p == path)
        .map_or_else(|| panic!("no request {path}"), |(_, r)| r)
}

fn folder_auth(converted: &Converted, name: &str) -> Auth {
    converted
        .bundle
        .items
        .iter()
        .find_map(|item| match item {
            BundleItem::Folder { name: n, auth, .. } if n == name => Some(auth.clone()),
            _ => None,
        })
        .unwrap()
}

fn variable(converted: &Converted, name: &str) -> Option<(String, bool, bool)> {
    converted
        .bundle
        .variables
        .iter()
        .find(|v| v.name.as_str() == name)
        .map(|v| (v.value.clone(), v.enabled, v.secret))
}

#[test]
fn folders_and_requests_keep_their_order() {
    let converted = shop();
    let mut all = Vec::new();

    requests(&converted.bundle.items, "", &mut all);

    let names: Vec<&str> = all.iter().map(|(p, _)| p.as_str()).collect();

    assert_eq!(
        names,
        [
            "Orders › List orders",
            "Orders › Get order",
            "Orders › Nested › Cancel order",
            "Login",
            "Upload",
            "Search",
            "Notes",
            "Signed",
        ]
    );
    assert_eq!(converted.requests, 8);
    assert_eq!(converted.folders, 2);
    assert_eq!(converted.bundle.name, "Shop");
}

#[test]
fn urls_split_their_query_and_name_path_variables() {
    let converted = shop();
    let list = request(&converted, "Orders › List orders");

    assert_eq!(list.method, Method::Get);
    assert_eq!(list.url, "{{baseUrl}}/orders");
    assert_eq!(
        list.params,
        [
            KeyValue::new("page", "1"),
            KeyValue {
                name: "limit".into(),
                value: "20".into(),
                enabled: false,
            },
        ]
    );
    assert!(!list.headers[1].enabled);
    assert_eq!(list.headers[1].value, "{{$uuid}}");

    let get = request(&converted, "Orders › Get order");

    assert_eq!(get.url, "{{baseUrl}}/orders/{{orderId}}");
    assert_eq!(get.auth, Auth::None);
    assert_eq!(
        variable(&converted, "orderId"),
        Some(("42".into(), true, false))
    );
}

#[test]
fn auth_is_inherited_where_postman_inherits() {
    let converted = shop();

    assert_eq!(
        converted.bundle.auth,
        Auth::Bearer {
            token: "{{token}}".into()
        }
    );
    assert_eq!(
        folder_auth(&converted, "Orders"),
        Auth::ApiKey {
            name: "X-Shop-Key".into(),
            value: "{{x_shop_key}}".into(),
            place: KeyPlace::Header,
        }
    );
    assert_eq!(
        request(&converted, "Orders › List orders").auth,
        Auth::Inherit
    );
    assert_eq!(
        request(&converted, "Orders › Nested › Cancel order").auth,
        Auth::Inherit
    );
    assert_eq!(request(&converted, "Signed").auth, Auth::None);
    assert_eq!(
        request(&converted, "Search").auth,
        Auth::Bearer {
            token: "{{access_token}}".into()
        }
    );
}

#[test]
fn bodies_of_every_kind() {
    let converted = shop();

    assert_eq!(
        request(&converted, "Orders › Nested › Cancel order").body,
        Body::Json("{\"at\": \"{{$iso_timestamp}}\", \"by\": \"{{api_key}}\"}".into())
    );
    assert_eq!(
        request(&converted, "Login").body,
        Body::Form(vec![
            KeyValue::new("user", "shopper"),
            KeyValue {
                name: "remember".into(),
                value: "true".into(),
                enabled: false,
            },
        ])
    );
    assert_eq!(
        request(&converted, "Upload").body,
        Body::Form(vec![KeyValue::new("title", "Receipt")])
    );

    let Body::Json(graphql) = request(&converted, "Search").body else {
        panic!("not JSON");
    };
    let graphql: Value = serde_json::from_str(&graphql).unwrap();

    assert_eq!(graphql["query"], "{ orders { id } }");
    assert_eq!(graphql["variables"]["first"], 10);
    assert_eq!(
        request(&converted, "Notes").body,
        Body::Text {
            content_type: "application/xml".into(),
            text: "<note>{{$randomFirstName}}</note>".into(),
        }
    );
}

#[test]
fn credentials_become_secrets_without_their_values() {
    let converted = shop();
    let whole = format!("{converted:?}");

    for value in [
        "fake-collection-token-value",
        "fake-api-key-value",
        "fake-shop-key-value",
        "fake-password-value",
        "fake-header-token-value",
        "fake-oauth-value",
        "fake-client-secret-value",
    ] {
        assert!(!whole.contains(value), "{value} was kept");
    }

    let login = request(&converted, "Login");

    assert_eq!(
        login.auth,
        Auth::Basic {
            username: "shopper".into(),
            password: "{{password}}".into(),
        }
    );
    assert_eq!(login.headers[0].value, "Bearer {{authorization}}");
    assert_eq!(
        variable(&converted, "api_key"),
        Some((String::new(), true, true))
    );
    assert_eq!(
        variable(&converted, "token"),
        Some((String::new(), true, true))
    );

    let (_, staging) = &converted.bundle.environments[0];
    let secret = staging
        .iter()
        .find(|v| v.name.as_str() == "client_secret")
        .unwrap();

    assert!(secret.secret && secret.value.is_empty());

    for name in [
        "token",
        "x_shop_key",
        "password",
        "authorization",
        "access_token",
        "client_secret",
    ] {
        assert!(
            converted.secrets.iter().any(|s| s == name),
            "{name} is not asked for"
        );
    }
}

#[test]
fn templates_alone_are_not_credentials() {
    let converted = convert(&json("legacy.postman_collection.json"), &[]).unwrap();
    let me = request(&converted, "Me");

    assert_eq!(
        me.auth,
        Auth::Basic {
            username: "{{user}}".into(),
            password: "{{password}}".into(),
        }
    );
    assert_eq!(
        me.headers,
        [
            KeyValue::new("Accept", "application/json"),
            KeyValue::new("X-Client", "curst"),
        ]
    );
    assert!(!format!("{converted:?}").contains("fake-v2-password"));
}

#[test]
fn names_curst_cannot_hold_are_renamed_everywhere() {
    let converted = shop();

    assert!(variable(&converted, "api key").is_none());
    assert!(variable(&converted, "api_key").is_some());
    assert!(
        converted
            .bundle
            .warnings
            .iter()
            .any(|w| w.contains("\"api key\""))
    );
}

#[test]
fn what_curst_cannot_do_is_warned_about() {
    let warnings = shop().bundle.warnings.join("\n");

    assert!(warnings.contains("2 pre-request and test scripts"));
    assert!(warnings.contains("Upload: file fields"));
    assert!(warnings.contains("$randomFirstName"));
    assert!(warnings.contains("awsv4"));
    assert!(warnings.contains("OAuth 2.0"));
}

#[test]
fn environments_keep_what_is_switched_off() {
    let converted = shop();
    let (name, staging) = &converted.bundle.environments[0];
    let unused = staging
        .iter()
        .find(|v| v.name.as_str() == "unused")
        .unwrap();

    assert_eq!(name, "Staging");
    assert!(!unused.enabled);
    assert_eq!(staging[0].value, "https://staging.shop.example.com");
}

#[test]
fn a_folder_reads_its_collection_and_environments() {
    let dir = tempfile::tempdir().unwrap();

    for name in [
        "shop.postman_collection.json",
        "shop.postman_environment.json",
    ] {
        std::fs::copy(fixture(name), dir.path().join(name)).unwrap();
    }

    assert!(looks_like_postman(dir.path()));

    let converted = read(dir.path(), &[]).unwrap();

    assert_eq!(converted.bundle.environments.len(), 1);

    std::fs::copy(
        fixture("legacy.postman_collection.json"),
        dir.path().join("legacy.postman_collection.json"),
    )
    .unwrap();

    let err = read(dir.path(), &[]).unwrap_err().to_string();

    assert!(err.contains("several Postman collections"), "{err}");
}

#[test]
fn other_files_are_not_postman() {
    let dir = tempfile::tempdir().unwrap();
    let spec = dir.path().join("openapi.json");

    std::fs::write(&spec, r#"{"openapi": "3.0.0", "paths": {}}"#).unwrap();

    assert!(!looks_like_postman(&spec));
    assert!(!looks_like_postman(dir.path()));
}

#[test]
fn version_1_is_refused() {
    let v1 = serde_json::json!({ "id": "x", "name": "Old", "requests": [], "order": [] });
    let err = convert(&v1, &[]).unwrap_err();

    assert!(err.contains("version 2.1"), "{err}");
}

#[test]
fn deep_nesting_is_refused() {
    let mut item = serde_json::json!({ "name": "leaf", "request": { "url": "https://x" } });

    for _ in 0..40 {
        item = serde_json::json!({ "name": "f", "item": [item] });
    }

    let root = serde_json::json!({
        "info": { "name": "Deep", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
        "item": [item],
    });

    assert!(convert(&root, &[]).unwrap_err().contains("nested"));
}

#[test]
fn a_folder_alone_takes_the_auth_it_inherited() {
    let root = json("shop.postman_collection.json");
    let nested = select(&root, "13382743-44444444-4444-4444-8444-444444444444").unwrap();
    let converted = convert(&nested, &[]).unwrap();

    assert_eq!(converted.bundle.name, "Nested");
    assert_eq!(converted.requests, 1);
    assert_eq!(
        converted.bundle.auth,
        Auth::ApiKey {
            name: "X-Shop-Key".into(),
            value: "{{x_shop_key}}".into(),
            place: KeyPlace::Header,
        }
    );
    assert_eq!(
        request(&converted, "Cancel order").url,
        "{{baseUrl}}/orders/{{orderId}}/cancel"
    );
}

#[test]
fn a_request_alone_is_a_collection_of_one() {
    let root = json("shop.postman_collection.json");
    let login = select(&root, "66666666-6666-4666-8666-666666666666").unwrap();
    let converted = convert(&login, &[]).unwrap();

    assert_eq!(converted.bundle.name, "Login");
    assert_eq!(converted.requests, 1);
    assert!(matches!(converted.bundle.auth, Auth::Bearer { .. }));
    assert!(select(&root, "99999999-9999-4999-8999-999999999999").is_err());
}

#[test]
fn the_api_answer_is_unwrapped() {
    let root = json("shop.postman_collection.json");
    let body = serde_json::json!({ "collection": root }).to_string();
    let converted = from_api(&body, Some("22222222-2222-4222-8222-222222222222")).unwrap();

    assert_eq!(converted.bundle.name, "List orders");
    assert!(from_api("<html>", None).is_err());
}

#[test]
fn imported_collections_hold_no_secret_values() {
    let dir = tempfile::tempdir().unwrap();
    let library = crate::store::Library::new(crate::store::Paths::under(dir.path().join("home")));
    let (collection, _) = library.import_postman(shop()).unwrap();
    let loaded = collection.load().unwrap().collection;

    assert_eq!(loaded.name, "Shop");
    assert_eq!(loaded.environments.len(), 1);
    assert!(
        loaded
            .variables
            .iter()
            .filter(|v| v.secret)
            .all(|v| v.value.is_empty())
    );
}

mod links {
    use super::super::link::parse;

    const UID: &str = "13382743-5c25cfc6-a3e5-4d99-8c9c-3317286df86b";
    const UUID: &str = "5c25cfc6-a3e5-4d99-8c9c-3317286df86b";

    fn ok(input: &str) -> super::Link {
        parse(input).unwrap().unwrap()
    }

    fn err(input: &str) -> String {
        parse(input).unwrap().unwrap_err()
    }

    #[test]
    fn ids_and_links_name_a_collection() {
        for input in [
            UID.to_owned(),
            UUID.to_owned(),
            format!("https://team.postman.co/workspace/Shop~abc/collection/{UID}"),
            format!("https://www.postman.com/team/shop/collection/{UID}/name"),
        ] {
            let link = ok(&input);

            assert!(link.needs_key, "{input}");
            assert!(link.only.is_none(), "{input}");
            assert!(link.url.starts_with("https://api.postman.com/collections/"));
        }
    }

    #[test]
    fn an_access_key_link_needs_no_key() {
        let link = ok(&format!(
            "https://api.postman.com/collections/{UID}?access_key=PMAT-ABC"
        ));

        assert!(!link.needs_key);
        assert!(link.url.ends_with("?access_key=PMAT-ABC"));
    }

    #[test]
    fn a_folder_after_the_collection_is_imported_alone() {
        let link = ok(&format!(
            "{UID} https://team.postman.co/workspace/Shop~abc/folder/{UID}"
        ));

        assert_eq!(link.only.as_deref(), Some(UID));
    }

    #[test]
    fn slug_links_have_no_id() {
        assert!(
            err("https://www.postman.com/meta/whatsapp-business-platform/collection/wlk6lh4/whatsapp-cloud-api")
                .contains("no id")
        );
        assert!(
            err("https://www.postman.com/meta/whatsapp-business-platform/folder/ypba0gk/phone-numbers")
                .contains("no id")
        );
        assert!(
            err(&format!(
                "https://www.postman.com/meta/whatsapp-business-platform/request/{UID}"
            ))
            .contains("collection's link or id")
        );
    }

    #[test]
    fn other_text_is_not_a_link() {
        assert!(parse("./shop.postman_collection.json").is_none());
        assert!(parse("https://example.com/openapi.json").is_none());
        assert!(parse("").is_none());
    }
}
