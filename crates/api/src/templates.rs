//! Pipelines to start from (docs/design/quantification.md §7):
//!
//! ```text
//! GET /api/templates → 200 { templates: [ { id, name, description, canvas, layout } ] }
//! ```
//!
//! A template is a canvas and its layout, checked into
//! `templates/<id>.json` with a name and a description. The server reads
//! them at startup and checks each canvas against the node library, so a
//! template that wouldn't validate stops the server instead of failing
//! later in someone's builder. "New pipeline" in the UI saves a template's
//! canvas as an ordinary pipeline (`POST /api/pipelines`): nothing links
//! the pipeline back to its template.

use std::fs;
use std::path::Path;

use anyhow::{Context, bail};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use compiler::canvas::Canvas;
use compiler::spec::SpecRegistry;
use compiler::validate::validate;
use serde::{Deserialize, Serialize};
use utoipa::{OpenApi, ToSchema};

use crate::AppState;
use crate::error::{ApiError, ErrorBody};
use crate::pipelines::{Layout, Position};
use crate::users::User;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/templates", get(list_templates))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(paths(list_templates))]
pub(crate) struct Docs;

/// One template as the server holds it and the UI receives it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Template {
    /// The file name without `.json`: `rnaseq_quant`.
    id: String,
    name: String,
    description: String,
    canvas: Canvas,
    // utoipa can't see through a type alias, so the schema names the type.
    #[schema(value_type = std::collections::BTreeMap<String, Position>)]
    layout: Layout,
}

/// The file's shape: everything but the id, which is its name.
/// `deny_unknown_fields` catches a misspelt key in a file we write
/// ourselves (unlike protocol documents, nothing older reads these).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateFile {
    name: String,
    description: String,
    canvas: Canvas,
    #[serde(default)]
    layout: Layout,
}

/// Read every `*.json` in `dir`, sorted by id, and check each canvas
/// against `registry`. A missing directory means no templates.
pub fn load_templates(dir: &Path, registry: &SpecRegistry) -> anyhow::Result<Vec<Template>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut templates = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        // `file_stem` is the name without its extension; `to_str` fails
        // only for names that aren't UTF-8.
        let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
            bail!("{}: the file name isn't UTF-8", path.display());
        };
        let text =
            fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        let file: TemplateFile =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        if let Err(errors) = validate(&file.canvas, registry) {
            let problems: Vec<String> = errors.iter().map(ToString::to_string).collect();
            bail!("template {}: {}", path.display(), problems.join("; "));
        }
        templates.push(Template {
            id: id.to_string(),
            name: file.name,
            description: file.description,
            canvas: file.canvas,
            layout: file.layout,
        });
    }
    templates.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(templates)
}

#[derive(Serialize, ToSchema)]
struct TemplateList {
    templates: Vec<Template>,
}

#[utoipa::path(
    get,
    path = "/api/templates",
    tag = "pipelines",
    responses(
        (status = 200, description = "Every template, by id", body = TemplateList),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn list_templates(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<TemplateList>, ApiError> {
    Ok(Json(TemplateList {
        templates: state.templates.as_ref().clone(),
    }))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;
    use sqlx::PgPool;

    use super::*;
    use crate::testing::{DEV_TOKEN, call, ui_state};

    /// The repo's templates load against the repo's library, and the list
    /// carries what "New pipeline" needs to save one.
    #[sqlx::test]
    async fn lists_the_repos_templates(pool: PgPool) {
        let state = ui_state(&pool).await;
        let reply = call(&state, "GET", "/api/templates", Some(DEV_TOKEN), None).await;
        assert_eq!(reply.status, StatusCode::OK);
        let templates = reply.json()["templates"].clone();
        let quant = templates
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "rnaseq_quant")
            .expect("the RNA-seq template");
        assert_eq!(quant["name"], "Standard RNA-seq (quantification)");
        let nodes = quant["canvas"]["nodes"].as_array().unwrap();
        // Every step has a place on the canvas.
        for node in nodes {
            let id = node["id"].as_str().unwrap();
            assert!(quant["layout"][id]["x"].is_number(), "{id} has no position");
        }
    }

    #[sqlx::test]
    async fn needs_the_token(pool: PgPool) {
        let state = ui_state(&pool).await;
        let reply = call(&state, "GET", "/api/templates", None, None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    /// A template whose canvas doesn't validate is refused at load, with
    /// the file and the problem in the message.
    #[sqlx::test]
    async fn an_invalid_template_stops_loading(pool: PgPool) {
        let state = ui_state(&pool).await;
        let dir = std::env::temp_dir().join(format!("jessie-templates-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let broken = json!({
            "name": "Broken",
            "description": "A step that isn't in the library.",
            "canvas": { "nodes": [ { "id": "x_1", "spec": "nope", "version": "0.1.0" } ], "edges": [] }
        });
        fs::write(dir.join("broken.json"), broken.to_string()).unwrap();
        let error = load_templates(&dir, &state.registry)
            .unwrap_err()
            .to_string();
        assert!(error.contains("broken.json"), "{error}");
        assert!(error.contains("nope"), "{error}");
    }

    #[test]
    fn a_missing_directory_is_no_templates() {
        let templates = load_templates(
            Path::new("/nonexistent/templates"),
            &SpecRegistry::default(),
        )
        .unwrap();
        assert!(templates.is_empty());
    }
}
