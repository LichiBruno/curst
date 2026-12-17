# Importing Postman collections

**i** in the sidebar, or `curst import`, takes any of:

- **a collection export**, version 2.0 or 2.1 (in Postman: the collection's
  menu, **Export**). Version 1 exports are refused; export them again as 2.1;
- **a folder** holding one collection export and its environment exports
  (`*.postman_environment.json`), which all come in together;
- **a Postman link or id**: the collection is fetched from the Postman API.

```sh
curst import ./Shop.postman_collection.json --env ./Staging.postman_environment.json
curst import ./postman-export/
curst import https://team.postman.co/workspace/Shop~1a2b/collection/12345-5c25cfc6-a3e5-4d99-8c9c-3317286df86b
curst import 12345-5c25cfc6-a3e5-4d99-8c9c-3317286df86b --only 12345-0f1e2d3c-4b5a-4968-8776-655443322110
```

## Links and the Postman API

A link must carry the collection's id: `<owner>-<uuid>`, or just the uuid.
Links copied from the Postman app (**Copy link**) do, and so does the **ID** on
a collection's **Info** panel. Public links such as
`postman.com/<team>/<workspace>/collection/wlk6lh4/<name>` carry a short name
instead, which only Postman's website can read; for those, copy the id from
the Info panel.

To import one folder or request of the collection, give its link or id after
the collection's: separated by a space in **i**, or with `--only` on the
command line. It becomes a collection of its own, with the auth it inherited
set on that collection.

The fetch needs a Postman API key (in Postman: **Settings**, **API keys**). Set
it in curst's Settings (**Ctrl+O**, then **p**), or paste a link and curst asks
for it first. Confirming an empty key removes the one kept. curst keeps it as
the global secret `{{postman_api_key}}`, asks once for approval to send it to
`api.postman.com`, and never sends it anywhere else. On the command line,
`POSTMAN_API_KEY` takes its place. A
collection shared through the API with an access key
(`https://api.postman.com/collections/<id>?access_key=PMAT-…`) needs no API
key.

A fetched collection comes without environments; export them from Postman and
import the files to have them.

## What it becomes

- folders and requests in Postman's order, with their methods, URLs, query
  parameters, headers and bodies; rows switched off stay switched off;
- auth on the collection, folders and requests, inherited where Postman
  inherits: basic, bearer and API key as they are, OAuth 2.0 as a bearer
  `{{access_token}}` to fill in;
- collection variables, and each environment with its variables;
- path variables such as `:id` become `{{id}}`, with the value Postman gave;
- `{{$guid}}`, `{{$randomUUID}}`, `{{$timestamp}}`, `{{$isoTimestamp}}` and
  `{{$randomInt}}` become curst's [built-in variables](collections.md);
- a variable name curst cannot hold, such as one with a space, is renamed, and
  every `{{name}}` that uses it changes with it;
- raw bodies stay JSON, XML, HTML or text, URL-encoded and form-data bodies
  become forms, and GraphQL bodies become JSON with `query` and `variables`.

Values that look like credentials (tokens, passwords, API keys, secret
variables, `Authorization` headers) are left out: each becomes a secret
variable with no value, and the import asks for them after.

## What is left out

Each of these is listed when the import finishes:

- pre-request and test scripts, which curst does not run;
- file fields of form-data bodies, and file bodies;
- auth types curst cannot send, such as AWS Signature, Digest, Hawk and NTLM;
  those requests have no auth;
- dynamic variables curst does not have, such as `{{$randomFirstName}}`;
- descriptions and saved example responses.
