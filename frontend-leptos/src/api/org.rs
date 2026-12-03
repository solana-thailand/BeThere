//! Organization writes for the super-admin Organizations section.
//!
//! The list read (`list_orgs`) lives with the campaign org picker in
//! `campaign.rs`. Create and update are super-admin only on the Worker
//! (`worker/src/handlers/orgs.rs`); anyone else gets 403.

use serde::Deserialize;

use event_checkin_domain::models::org::{CreateOrgRequest, UpdateOrgRequest};

use super::types::ApiError;
use super::{api_post_json, api_put_json};

/// `POST /api/orgs` response.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct CreatedOrg {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// `PUT /api/orgs/{id}` response.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct UpdatedOrg {
    #[serde(default)]
    pub id: String,
}

/// POST /api/orgs — create an organization (super admin).
pub async fn create_org(req: &CreateOrgRequest) -> Result<CreatedOrg, ApiError> {
    api_post_json("/orgs", req).await
}

/// PUT /api/orgs/{id} — update an organization (super admin).
pub async fn update_org(id: &str, req: &UpdateOrgRequest) -> Result<UpdatedOrg, ApiError> {
    let encoded = js_sys::encode_uri_component(id);
    api_put_json(&format!("/orgs/{encoded}"), req).await
}
