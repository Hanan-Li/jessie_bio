//! The API's OpenAPI description (docs/UX.md §9): every UI endpoint, its
//! parameters, and the exact shape of each request and response, as one
//! JSON document.
//!
//! ```text
//! GET /api/openapi.json → 200 the description
//! ```
//!
//! It is built from the Rust code itself: `#[derive(ToSchema)]` on each
//! request and response struct describes its JSON, and `#[utoipa::path]` on
//! each handler describes the endpoint. Each module collects its own
//! handlers in a `Docs` struct (handlers are private to their module, so
//! only it can name them); [`description`] merges them.
//!
//! A copy is checked in as `crates/api/openapi.json`, and the web UI's
//! TypeScript types are generated from that copy. The test below fails
//! when the copy is stale, so a change to a response shows up in review and
//! in the frontend's type check. The agent endpoints are left out: the
//! agent is Rust and shares the `protocol` crate's types directly.

use axum::Json;
use axum::routing::get;
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::error::ErrorBody;
use crate::{
    AppState, compute, datasets, export, inventory, node_specs, pipelines, run_files, runs,
    templates,
};

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/api/openapi.json", get(|| async { Json(description()) }))
}

/// What every module shares: the title, the error body, and how to sign
/// in.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Jessie Bio API",
        description = "The control plane's UI endpoints (docs/design/api.md). Every error has the `ErrorBody` shape."
    ),
    components(schemas(ErrorBody)),
    modifiers(&DevToken),
    security(("dev_token" = []))
)]
struct ApiDoc;

/// `Modify` is utoipa's hook for what the attributes can't say: here, the
/// bearer-token scheme that `security(("dev_token" = []))` refers to.
struct DevToken;

impl Modify for DevToken {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        // `get_or_insert_with`: use the components that exist, or start
        // empty ones, and get a mutable reference either way.
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "dev_token",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .description(Some(
                        "The development token the API was started with (`JESSIE_DEV_TOKEN`)",
                    ))
                    .build(),
            ),
        );
    }
}

/// Request bodies, where an `Option` field may be left out.
const REQUEST_SCHEMAS: [&str; 12] = [
    "NewInventory",
    "ValidateRequest",
    "CreatePipeline",
    "NewDataset",
    "NewDatasetLocation",
    "NewSample",
    "NewFile",
    "LaunchRequest",
    "Canvas",
    "Node",
    "Edge",
    "CanvasPortRef",
];

/// The API always writes every field of a response, `null` when there's
/// nothing, but utoipa marks each `Option` field as one that may be
/// missing. That would make every such field `field?: T | null` in
/// TypeScript, so the frontend would have to handle a case that never
/// happens. This marks every property of every response object required.
struct ResponsesComplete;

impl Modify for ResponsesComplete {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::RefOr;
        use utoipa::openapi::schema::Schema;

        let Some(components) = openapi.components.as_mut() else {
            return;
        };
        for (name, schema) in components.schemas.iter_mut() {
            if REQUEST_SCHEMAS.contains(&name.as_str()) {
                continue;
            }
            // `if let` with a pattern: only plain objects have properties
            // to require; enums, `oneOf`s and references are left alone.
            if let RefOr::T(Schema::Object(object)) = schema {
                object.required = object.properties.keys().cloned().collect();
            }
        }
    }
}

/// The whole description: the shared part plus each module's endpoints.
pub fn description() -> utoipa::openapi::OpenApi {
    let mut doc = ApiDoc::openapi();
    for part in [
        node_specs::Docs::openapi(),
        pipelines::Docs::openapi(),
        export::Docs::openapi(),
        datasets::Docs::openapi(),
        inventory::Docs::openapi(),
        compute::Docs::openapi(),
        runs::Docs::openapi(),
        run_files::Docs::openapi(),
        templates::Docs::openapi(),
    ] {
        doc.merge(part);
    }
    // After merging: a modifier in `#[openapi(modifiers(…))]` would run on
    // `ApiDoc` alone, before the modules' schemas are in.
    ResponsesComplete.modify(&mut doc);
    doc
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// The checked-in copy, like the compiler's golden files (CLAUDE.md):
    /// after an intended change, `UPDATE_EXPECTED=1 cargo test -p api`
    /// rewrites it, and the diff shows what the frontend will see.
    #[test]
    fn checked_in_description_is_up_to_date() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("openapi.json");
        let current = serde_json::to_string_pretty(&description()).unwrap() + "\n";
        if std::env::var_os("UPDATE_EXPECTED").is_some() {
            std::fs::write(&path, &current).unwrap();
            return;
        }
        let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            current == checked_in,
            "crates/api/openapi.json is stale: run `UPDATE_EXPECTED=1 cargo test -p api`, \
             review the diff, then `npm run generate` in web/"
        );
    }

    /// Served without a token: it describes the API, it holds no data.
    #[sqlx::test(migrations = "./migrations")]
    async fn serves_the_description(pool: sqlx::PgPool) {
        let state = crate::testing::ui_state(&pool).await;
        let reply = crate::testing::call(&state, "GET", "/api/openapi.json", None, None).await;
        assert_eq!(reply.status, axum::http::StatusCode::OK);
        assert_eq!(reply.json()["info"]["title"], "Jessie Bio API");
    }

    #[test]
    fn describes_every_ui_endpoint() {
        let doc = description();
        let paths: Vec<&str> = doc.paths.paths.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "/api/compute-envs",
                "/api/datasets",
                "/api/datasets/check",
                "/api/datasets/{id}",
                "/api/inventories",
                "/api/inventories/{id}",
                "/api/node-specs",
                "/api/pipeline-versions/{id}",
                "/api/pipeline-versions/{id}/export",
                "/api/pipelines",
                "/api/pipelines/{id}",
                "/api/run-files/{id}/content",
                "/api/run-files/{id}/link",
                "/api/runs",
                "/api/runs/{id}",
                "/api/runs/{id}/cancel",
                "/api/templates",
                "/api/validate",
            ]
        );
        // Response fields are always present, `null` or not.
        let schemas = doc.components.as_ref().unwrap().schemas.clone();
        let utoipa::openapi::RefOr::T(utoipa::openapi::schema::Schema::Object(run)) =
            &schemas["RunView"]
        else {
            panic!("RunView is an object");
        };
        assert!(run.required.contains(&"finished_at".to_string()));
        let utoipa::openapi::RefOr::T(utoipa::openapi::schema::Schema::Object(create)) =
            &schemas["CreatePipeline"]
        else {
            panic!("CreatePipeline is an object");
        };
        assert!(!create.required.contains(&"layout".to_string()));

        // Every schema a path refers to is defined.
        let json = serde_json::to_string(&doc).unwrap();
        for reference in json.split("\"#/components/schemas/").skip(1) {
            let name = &reference[..reference.find('"').unwrap()];
            assert!(schemas.contains_key(name), "no schema `{name}`");
        }
    }
}
