//! What happens when a job finishes (plan C3): one `match` over [`Kind`], no closures.

use pumpkin_plugin_api::Server;
use skins_core::model::SkinProperty;
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::apply::apply_skin;
use crate::jobs::{Kind, Output};
use crate::state::with_marks;
use crate::util::{now_ms, to_wit, value_hash};

pub async fn on_complete(server: &Server, kind: Kind, out: Output, started_ms: i64) {
    match (kind, out) {
        (Kind::Login { uuid, name }, Output::Login(result)) => {
            let property = match result {
                Ok(Some(found)) => found.property,
                Ok(None) => None,
                // A DataRequestException is swallowed at debug level (spec09 §2.1).
                Err(e) => {
                    debug!("Login skin lookup of {name} failed: {e}");
                    None
                }
            };
            login_resolved(server, uuid, &name, property).await;
        }
        (Kind::IpcApply { uuid }, Output::Login(result)) => {
            // `SharedSkinApplier.applySkin(player)`: the result, or EMPTY_SKIN when nothing resolves.
            let property = match result {
                Ok(Some(found)) => found.property,
                _ => None,
            };
            apply_skin(server, uuid, property.unwrap_or_else(SkinProperty::empty), true).await;
        }
        (Kind::Command { id }, out) => crate::commands::on_job(server, id, out).await,
        (Kind::DebugRefresh { target }, Output::Update(result)) => match result {
            Ok(Some(property)) => {
                info!("DEBUG refresh: value={}", value_hash(&property.value));
                apply_skin(server, target, property, true).await;
            }
            Ok(None) => info!("DEBUG refresh: no skin data"),
            Err(e) => info!("DEBUG refresh: failed: {e}"),
        },
        (Kind::DebugHttp { url }, Output::Raw(result)) => {
            let ms = now_ms().saturating_sub(started_ms);
            match result {
                Ok(resp) => info!(
                    "HTTP {url} status={} len={} ms={ms}",
                    resp.status,
                    resp.body.len()
                ),
                Err(e) => info!("HTTP {url} failed after {ms} ms: {e}"),
            }
        }
        (Kind::Selftest { name }, out) => crate::selftest::on_job(name, out),
        (Kind::UpdateCheck { cause }, out) => crate::update::on_result(cause, out),
        (Kind::Recommendations, _) => debug!("The recommendations feed finished"),
        (kind, _) => warn!("job {kind:?} finished with a mismatching output"),
    }
}

/// The login resolution of `uuid` finished (E3).
async fn login_resolved(server: &Server, uuid: Uuid, name: &str, property: Option<SkinProperty>) {
    let now = with_marks(|m| {
        let phase = m.login.remove(&uuid)?;
        let (next, now) = phase.on_resolved(property);
        m.login.insert(uuid, next);
        Some(now)
    });
    match now {
        // The player left (or never logged in): nothing to apply, the data is stored.
        None => debug!("Login resolution of {name} finished, player is gone"),
        Some(None) => {}
        Some(Some(property)) => {
            // Join path: no sound (spec01 fact 12).
            if server.get_player_by_uuid(to_wit(uuid)).is_some() {
                apply_skin(server, uuid, property, false).await;
            }
        }
    }
}
