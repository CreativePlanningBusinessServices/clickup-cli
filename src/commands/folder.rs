use serde_json::{Value, json};

use crate::client::CuClient;
use crate::commands::pass_through;
use crate::error::CliError;

/// Lists the folders in a space.
///
/// # Errors
///
/// Returns any error from the request (see [`CuClient::request`]).
pub async fn list(client: &CuClient, space_id: &str, archived: bool) -> Result<Value, CliError> {
    let path = format!("/api/v2/space/{space_id}/folder");
    let query = [("archived".to_string(), archived.to_string())];
    let response = client
        .request(reqwest::Method::GET, &path, &query, None)
        .await?;
    Ok(pass_through(response))
}

/// Fetches one folder.
///
/// # Errors
///
/// Returns any error from the request (see [`CuClient::request`]).
pub async fn get(
    client: &CuClient,
    folder_id: &str,
    include_subfolders: bool,
) -> Result<Value, CliError> {
    let path = format!("/api/v2/folder/{folder_id}");
    let query = [(
        "include_subfolders".to_string(),
        include_subfolders.to_string(),
    )];
    let response = client
        .request(reqwest::Method::GET, &path, &query, None)
        .await?;
    Ok(pass_through(response))
}

/// Creates a folder in a space from `data`.
///
/// # Errors
///
/// Returns any error from the request (see [`CuClient::request`]).
pub async fn create(client: &CuClient, space_id: &str, data: Value) -> Result<Value, CliError> {
    let path = format!("/api/v2/space/{space_id}/folder");
    let response = client
        .request(reqwest::Method::POST, &path, &[], Some(data))
        .await?;
    Ok(pass_through(response))
}

/// Updates a folder with the fields in `data`.
///
/// # Errors
///
/// Returns any error from the request (see [`CuClient::request`]).
pub async fn update(client: &CuClient, folder_id: &str, data: Value) -> Result<Value, CliError> {
    let path = format!("/api/v2/folder/{folder_id}");
    let response = client
        .request(reqwest::Method::PUT, &path, &[], Some(data))
        .await?;
    Ok(pass_through(response))
}

/// ClickUp's delete returns 204 with no body; synthesize an acknowledgement instead of
/// surfacing the bare status code.
///
/// # Errors
///
/// Returns any error from the request (see [`CuClient::request`]).
pub async fn delete(client: &CuClient, folder_id: &str) -> Result<Value, CliError> {
    let path = format!("/api/v2/folder/{folder_id}");
    client
        .request(reqwest::Method::DELETE, &path, &[], None)
        .await?;
    Ok(json!({"deleted": true, "id": folder_id}))
}

/// Moves a folder into the space named in `data`.
///
/// # Errors
///
/// Returns any error from the request (see [`CuClient::request`]).
pub async fn move_folder(
    client: &CuClient,
    folder_id: &str,
    data: Value,
) -> Result<Value, CliError> {
    let path = format!("/api/v2/folder/{folder_id}/position");
    let response = client
        .request(reqwest::Method::PUT, &path, &[], Some(data))
        .await?;
    Ok(pass_through(response))
}

/// Creates a folder in a space from a folder template, with the overrides in `data`.
///
/// # Errors
///
/// Returns any error from the request (see [`CuClient::request`]).
pub async fn from_template(
    client: &CuClient,
    space_id: &str,
    template_id: &str,
    data: Value,
) -> Result<Value, CliError> {
    let path = format!("/api/v2/space/{space_id}/folder_template/{template_id}");
    let response = client
        .request(reqwest::Method::POST, &path, &[], Some(data))
        .await?;
    Ok(pass_through(response))
}
