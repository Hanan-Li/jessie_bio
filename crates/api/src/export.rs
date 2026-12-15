//! Export as Nextflow (docs/design/compiler.md §4):
//!
//! ```text
//! GET /api/pipeline-versions/{id}/export → 200 application/zip
//! ```
//!
//! A zip of every job's generated Nextflow project and a README, compiled
//! on request the same way a launch compiles, so it needs no run. What's
//! in it is the compiler's decision (`compiler::export`); this module
//! only reads the version and zips the files.

use std::io::{Cursor, Write};

use anyhow::Context;
use axum::Router;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use compiler::canvas::Canvas;
use compiler::execution_plan::ExecutionPlan;
use compiler::export::export_files;
use sqlx::types::Json as JsonColumn;
use utoipa::OpenApi;
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::AppState;
use crate::error::{ApiError, ErrorBody};
use crate::pipelines;
use crate::run_files::safe_file_name;
use crate::users::User;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/pipeline-versions/{id}/export", get(export))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(paths(export))]
pub(crate) struct Docs;

#[utoipa::path(
    get,
    path = "/api/pipeline-versions/{id}/export",
    tag = "pipelines",
    params(("id" = Uuid, Path, description = "The pipeline version")),
    responses(
        (status = 200, description = "A zip: README.md and one Nextflow project per job (`job-<n>/`)", content_type = "application/zip"),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 404, description = "No such pipeline version", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn export(
    State(state): State<AppState>,
    _user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Response, ApiError> {
    let Path(version_id) = id?;
    let row: Option<(String, i32, JsonColumn<Canvas>)> = sqlx::query_as(
        "SELECT p.name, v.version, v.canvas
         FROM pipeline_versions v JOIN pipelines p ON p.id = v.pipeline_id
         WHERE v.id = $1",
    )
    .bind(version_id)
    .fetch_optional(&state.pool)
    .await?;
    let (name, version, JsonColumn(canvas)) =
        row.ok_or_else(|| ApiError::not_found("pipeline version"))?;

    let plan = ExecutionPlan::build(pipelines::check(&canvas, &state.registry)?);
    let title = format!("{name} (v{version})");
    let files = export_files(&plan, &state.registry, &title)?;
    let folder = safe_file_name(&format!("{name}-v{version}"));
    let bytes = zip_files(&folder, &files).context("zipping the export")?;

    let headers = [
        (CONTENT_TYPE, "application/zip".to_string()),
        (CACHE_CONTROL, "no-store".to_string()),
        (
            CONTENT_DISPOSITION,
            format!("attachment; filename=\"{folder}.zip\""),
        ),
    ];
    Ok((headers, bytes).into_response())
}

/// Zip `files` under one top folder, so unzipping makes one directory.
/// The archive is built in memory: exports are a few small text files.
fn zip_files(
    folder: &str,
    files: &std::collections::BTreeMap<String, String>,
) -> anyhow::Result<Vec<u8>> {
    // `Cursor` lets a `Vec<u8>` act as a seekable file, which the zip
    // writer needs to go back and fill in each entry's size.
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    for (path, text) in files {
        zip.start_file(format!("{folder}/{path}"), options)?;
        zip.write_all(text.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use axum::http::StatusCode;
    use serde_json::json;
    use sqlx::PgPool;
    use zip::ZipArchive;

    use super::*;
    use crate::testing::*;

    #[sqlx::test(migrations = "./migrations")]
    async fn exports_a_saved_version_as_a_zip(pool: PgPool) {
        let state = ui_state(&pool).await;
        let body = json!({ "name": "QC", "canvas": test_canvas() });
        let saved = call(
            &state,
            "POST",
            "/api/pipelines",
            Some(DEV_TOKEN),
            Some(body),
        )
        .await;
        let version = saved.json()["pipeline_version_id"]
            .as_str()
            .unwrap()
            .to_string();

        let reply = call(
            &state,
            "GET",
            &format!("/api/pipeline-versions/{version}/export"),
            Some(DEV_TOKEN),
            None,
        )
        .await;

        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.headers["content-type"], "application/zip");
        assert_eq!(
            reply.headers["content-disposition"],
            "attachment; filename=\"QC-v1.zip\""
        );
        let mut zip = ZipArchive::new(Cursor::new(reply.bytes)).unwrap();
        let mut names: Vec<String> = zip
            .file_names()
            .map(|name| name.unwrap().to_string())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "QC-v1/README.md",
                "QC-v1/job-0/job.json",
                "QC-v1/job-0/main.nf",
                "QC-v1/job-0/modules/fastqc/0.2.0/main.nf",
                "QC-v1/job-0/modules/multiqc/0.2.0/main.nf",
                "QC-v1/job-0/nextflow.config",
            ]
        );
        let mut config = String::new();
        zip.by_name("QC-v1/job-0/nextflow.config")
            .unwrap()
            .read_to_string(&mut config)
            .unwrap();
        assert!(
            config.contains("withName: 'MULTIQC_multiqc_1' { ext.args = '--title \\'Demo QC\\'' }"),
            "{config}"
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn unknown_versions_are_404(pool: PgPool) {
        let state = ui_state(&pool).await;
        let uri = format!("/api/pipeline-versions/{}/export", Uuid::nil());
        let reply = call(&state, "GET", &uri, Some(DEV_TOKEN), None).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
    }
}
