//! Service availability checker state machine (`/sr status` & startup check, spec03 §9, Plan C6).

use uuid::Uuid;

use crate::connections::http::{HttpEvent, HttpStep};
use crate::connections::mojang::{
    MojangSettings, UUID_MOJANG_NEW, build_mojang_batch_request, build_read_url_request,
    eclipse_profile_url, eclipse_uuid_url, elyby_signed_url, mojang_profile_url,
    parse_eclipse_profile_response, parse_eclipse_uuid_response, parse_elyby_signed_response,
    parse_mojang_batch_uuid_response, parse_mojang_profile_response,
};
use crate::connections::{MetricsCounter, Rng, Service};
use crate::model::SkinProperty;
use crate::utils::RateLimitBackoff;
use crate::uuid_utils::format_dashed;

/// Startup critical banner logged when `min_one_service_unavailable()` is true (spec03 §9).
pub const OFFLINE_CRITICAL_BANNER: [&str; 4] = [
    "§c[§4Critical§c] ------------------[§2SkinsRestorer §cis §c§l§nOFFLINE§r§c] -------------------------",
    "§c[§4Critical§c] §cPlugin currently can't fetch new skins due to blocked connection!",
    "§c[§4Critical§c] §cSee https://skinsrestorer.net/firewall for steps to resolve your issue!",
    "§c[§4Critical§c] ----------------------------------------------------------------------",
];

/// Fixed test accounts polled by `ServiceCheckerService` (spec03 §9).
pub const SERVICE_CHECK_ACCOUNTS: [(&str, &str); 4] = [
    ("xknat", "7dcfc130-344a-4719-9fbe-3176bc2075c6"),
    ("jeb_", "853c80ef-3c37-49fd-aa49-938b674adae6"),
    ("Dinnerbone", "61699b2e-d327-4a01-9f1e-0ea8c3f06bc6"),
    ("Grumm", "e6b5c088-0680-44df-9e1b-9bf11792291b"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceCheckType {
    Uuid,
    Profile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceCheckResult {
    pub message: String,
    pub success: bool,
    pub check_type: ServiceCheckType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceCheckResponse {
    pub results: Vec<ServiceCheckResult>,
}

impl ServiceCheckResponse {
    #[must_use]
    pub fn all_fully_successful(&self) -> bool {
        self.results.iter().all(|r| r.success)
    }

    #[must_use]
    pub fn success_count(&self, check_type: ServiceCheckType) -> usize {
        self.results
            .iter()
            .filter(|r| r.check_type == check_type && r.success)
            .count()
    }

    #[must_use]
    pub fn total_count(&self, check_type: ServiceCheckType) -> usize {
        self.results
            .iter()
            .filter(|r| r.check_type == check_type)
            .count()
    }

    /// True when either UUID or Profile checks have 0 successes (spec03 §9).
    #[must_use]
    pub fn min_one_service_unavailable(&self) -> bool {
        self.success_count(ServiceCheckType::Uuid) == 0
            || self.success_count(ServiceCheckType::Profile) == 0
    }
}

fn format_uuid_ok(service: &str, name: &str, uuid: Uuid) -> String {
    format!("{service} <green>✔ {name} UUID: <aqua>{}", format_dashed(uuid))
}

fn format_profile_ok(service: &str, target: &str, prop: &SkinProperty) -> String {
    format!(
        "{service} <green>✔ {target} Profile: <aqua>SkinProperty(value={}, signature={})",
        prop.value, prop.signature
    )
}

fn format_err_empty(service: &str, kind: &str) -> String {
    format!("{service} <red>✘ Error getting {kind}")
}

fn format_err_exception(service: &str, kind: &str, err: &str) -> String {
    format!("{service} <red>✘ Error getting {kind}: {err}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckStage {
    Start,
    MojangUuid,
    EclipseUuid,
    MojangProfile,
    EclipseProfile,
    ElyByProfile,
    Finished,
}

/// Pure sequential state machine executing the 4 (or 5 with Ely.by) service checks of spec03 §9.
#[derive(Debug, Clone)]
pub struct ServiceCheckerMachine {
    account_name: String,
    account_uuid: Uuid,
    stage: CheckStage,
    results: Vec<ServiceCheckResult>,
}

impl ServiceCheckerMachine {
    /// Pick one random test account using the injected RNG.
    #[must_use]
    pub fn new(rng: &mut impl Rng) -> Self {
        let idx = rng.gen_range_usize(SERVICE_CHECK_ACCOUNTS.len());
        let (name, uuid_str) = SERVICE_CHECK_ACCOUNTS
            .get(idx)
            .copied()
            .unwrap_or(("xknat", "7dcfc130-344a-4719-9fbe-3176bc2075c6"));
        let uuid = Uuid::parse_str(uuid_str).unwrap_or_else(|_| Uuid::nil());
        Self::with_account(name, uuid)
    }

    /// Deterministic constructor for unit tests.
    #[must_use]
    pub fn with_account(name: impl Into<String>, uuid: Uuid) -> Self {
        Self {
            account_name: name.into(),
            account_uuid: uuid,
            stage: CheckStage::Start,
            results: Vec::with_capacity(5),
        }
    }

    #[must_use]
    pub fn account_name(&self) -> &str {
        &self.account_name
    }

    #[must_use]
    pub const fn account_uuid(&self) -> Uuid {
        self.account_uuid
    }

    pub fn start(
        &mut self,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<ServiceCheckResponse> {
        self.begin_mojang_uuid(settings, backoff, metrics, now_ms)
    }

    pub fn step(
        &mut self,
        event: HttpEvent,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<ServiceCheckResponse> {
        match self.stage {
            CheckStage::Start => self.start(settings, backoff, metrics, now_ms),
            CheckStage::MojangUuid => {
                match event {
                    HttpEvent::Response(resp) => {
                        metrics.increment(Service::MojangUuid);
                        let names = [self.account_name.clone()];
                        match parse_mojang_batch_uuid_response(
                            UUID_MOJANG_NEW,
                            &names,
                            &resp,
                            backoff,
                            now_ms,
                        ) {
                            Ok(list) => match list.into_iter().next().flatten() {
                                Some(uuid) => self.push_result(
                                    format_uuid_ok("Mojang", &self.account_name, uuid),
                                    true,
                                    ServiceCheckType::Uuid,
                                ),
                                None => self.push_result(
                                    format_err_empty("Mojang", "UUID"),
                                    false,
                                    ServiceCheckType::Uuid,
                                ),
                            },
                            Err(e) => self.push_result(
                                format_err_exception("Mojang", "UUID", &e.to_string()),
                                false,
                                ServiceCheckType::Uuid,
                            ),
                        }
                    }
                    HttpEvent::TransportError(msg) => self.push_result(
                        format_err_exception("Mojang", "UUID", &msg),
                        false,
                        ServiceCheckType::Uuid,
                    ),
                    HttpEvent::Wake => self.push_result(
                        format_err_empty("Mojang", "UUID"),
                        false,
                        ServiceCheckType::Uuid,
                    ),
                }
                self.begin_eclipse_uuid(settings, metrics)
            }
            CheckStage::EclipseUuid => {
                match event {
                    HttpEvent::Response(resp) => match parse_eclipse_uuid_response(&resp) {
                        Ok(Some(uuid)) => self.push_result(
                            format_uuid_ok("Eclipse", &self.account_name, uuid),
                            true,
                            ServiceCheckType::Uuid,
                        ),
                        Ok(None) => self.push_result(
                            format_err_empty("Eclipse", "UUID"),
                            false,
                            ServiceCheckType::Uuid,
                        ),
                        Err(e) => self.push_result(
                            format_err_exception("Eclipse", "UUID", &e.to_string()),
                            false,
                            ServiceCheckType::Uuid,
                        ),
                    },
                    HttpEvent::TransportError(msg) => self.push_result(
                        format_err_exception("Eclipse", "UUID", &msg),
                        false,
                        ServiceCheckType::Uuid,
                    ),
                    HttpEvent::Wake => self.push_result(
                        format_err_empty("Eclipse", "UUID"),
                        false,
                        ServiceCheckType::Uuid,
                    ),
                }
                self.begin_mojang_profile(settings, metrics)
            }
            CheckStage::MojangProfile => {
                let uuid_str = format_dashed(self.account_uuid);
                match event {
                    HttpEvent::Response(resp) => match parse_mojang_profile_response(&resp) {
                        Ok(Some(prop)) => self.push_result(
                            format_profile_ok("Mojang", &uuid_str, &prop),
                            true,
                            ServiceCheckType::Profile,
                        ),
                        Ok(None) => self.push_result(
                            format_err_empty("Mojang", "Profile"),
                            false,
                            ServiceCheckType::Profile,
                        ),
                        Err(e) => self.push_result(
                            format_err_exception("Mojang", "Profile", &e.to_string()),
                            false,
                            ServiceCheckType::Profile,
                        ),
                    },
                    HttpEvent::TransportError(msg) => self.push_result(
                        format_err_exception("Mojang", "Profile", &msg),
                        false,
                        ServiceCheckType::Profile,
                    ),
                    HttpEvent::Wake => self.push_result(
                        format_err_empty("Mojang", "Profile"),
                        false,
                        ServiceCheckType::Profile,
                    ),
                }
                self.begin_eclipse_profile(settings, metrics)
            }
            CheckStage::EclipseProfile => {
                let uuid_str = format_dashed(self.account_uuid);
                match event {
                    HttpEvent::Response(resp) => match parse_eclipse_profile_response(&resp) {
                        Ok(Some(prop)) => self.push_result(
                            format_profile_ok("Eclipse", &uuid_str, &prop),
                            true,
                            ServiceCheckType::Profile,
                        ),
                        Ok(None) => self.push_result(
                            format_err_empty("Eclipse", "Profile"),
                            false,
                            ServiceCheckType::Profile,
                        ),
                        Err(e) => self.push_result(
                            format_err_exception("Eclipse", "Profile", &e.to_string()),
                            false,
                            ServiceCheckType::Profile,
                        ),
                    },
                    HttpEvent::TransportError(msg) => self.push_result(
                        format_err_exception("Eclipse", "Profile", &msg),
                        false,
                        ServiceCheckType::Profile,
                    ),
                    HttpEvent::Wake => self.push_result(
                        format_err_empty("Eclipse", "Profile"),
                        false,
                        ServiceCheckType::Profile,
                    ),
                }
                self.begin_elyby_profile_or_finish(settings, metrics)
            }
            CheckStage::ElyByProfile => {
                match event {
                    HttpEvent::Response(resp) => match parse_elyby_signed_response(&resp) {
                        Ok(Some(prop)) => self.push_result(
                            format_profile_ok("Ely.by", &self.account_name, &prop),
                            true,
                            ServiceCheckType::Profile,
                        ),
                        Ok(None) => self.push_result(
                            format_err_empty("Ely.by", "Profile"),
                            false,
                            ServiceCheckType::Profile,
                        ),
                        Err(e) => self.push_result(
                            format_err_exception("Ely.by", "Profile", &e.to_string()),
                            false,
                            ServiceCheckType::Profile,
                        ),
                    },
                    HttpEvent::TransportError(msg) => self.push_result(
                        format_err_exception("Ely.by", "Profile", &msg),
                        false,
                        ServiceCheckType::Profile,
                    ),
                    HttpEvent::Wake => self.push_result(
                        format_err_empty("Ely.by", "Profile"),
                        false,
                        ServiceCheckType::Profile,
                    ),
                }
                self.finish()
            }
            CheckStage::Finished => self.finish(),
        }
    }

    fn push_result(&mut self, message: String, success: bool, check_type: ServiceCheckType) {
        self.results.push(ServiceCheckResult {
            message,
            success,
            check_type,
        });
    }

    fn begin_mojang_uuid(
        &mut self,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<ServiceCheckResponse> {
        let names = [self.account_name.clone()];
        match build_mojang_batch_request(settings, UUID_MOJANG_NEW, &names, backoff, now_ms) {
            Ok(req) => {
                self.stage = CheckStage::MojangUuid;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.push_result(
                    format_err_exception("Mojang", "UUID", &e.to_string()),
                    false,
                    ServiceCheckType::Uuid,
                );
                self.begin_eclipse_uuid(settings, metrics)
            }
        }
    }

    fn begin_eclipse_uuid(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<ServiceCheckResponse> {
        let url = eclipse_uuid_url(&self.account_name);
        match build_read_url_request(settings, &url, Service::EclipseUuid, metrics) {
            Ok(req) => {
                self.stage = CheckStage::EclipseUuid;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.push_result(
                    format_err_exception("Eclipse", "UUID", &e.to_string()),
                    false,
                    ServiceCheckType::Uuid,
                );
                self.begin_mojang_profile(settings, metrics)
            }
        }
    }

    fn begin_mojang_profile(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<ServiceCheckResponse> {
        let url = mojang_profile_url(self.account_uuid);
        match build_read_url_request(settings, &url, Service::MojangProfile, metrics) {
            Ok(req) => {
                self.stage = CheckStage::MojangProfile;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.push_result(
                    format_err_exception("Mojang", "Profile", &e.to_string()),
                    false,
                    ServiceCheckType::Profile,
                );
                self.begin_eclipse_profile(settings, metrics)
            }
        }
    }

    fn begin_eclipse_profile(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<ServiceCheckResponse> {
        let url = eclipse_profile_url(self.account_uuid);
        match build_read_url_request(settings, &url, Service::EclipseProfile, metrics) {
            Ok(req) => {
                self.stage = CheckStage::EclipseProfile;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.push_result(
                    format_err_exception("Eclipse", "Profile", &e.to_string()),
                    false,
                    ServiceCheckType::Profile,
                );
                self.begin_elyby_profile_or_finish(settings, metrics)
            }
        }
    }

    fn begin_elyby_profile_or_finish(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<ServiceCheckResponse> {
        if !settings.ely_by_enabled {
            return self.finish();
        }
        let url = elyby_signed_url(&self.account_name);
        match build_read_url_request(settings, &url, Service::ElyByProfile, metrics) {
            Ok(req) => {
                self.stage = CheckStage::ElyByProfile;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.push_result(
                    format_err_exception("Ely.by", "Profile", &e.to_string()),
                    false,
                    ServiceCheckType::Profile,
                );
                self.finish()
            }
        }
    }

    fn finish(&mut self) -> HttpStep<ServiceCheckResponse> {
        self.stage = CheckStage::Finished;
        HttpStep::Done(ServiceCheckResponse {
            results: self.results.clone(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections::http::{HttpResponse, plugin_user_agent};

    #[test]
    fn service_checker_runs_4_or_5_checks_and_computes_availability() {
        let settings = MojangSettings {
            ely_by_enabled: true,
            no_connections: false,
            user_agent: plugin_user_agent("0.1.0"),
        };
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let xknat = Uuid::parse_str("7dcfc130-344a-4719-9fbe-3176bc2075c6").unwrap();
        let mut m = ServiceCheckerMachine::with_account("xknat", xknat);

        // 1. Mojang UUID
        assert!(matches!(
            m.start(&settings, &mut backoff, &mut metrics, 1_000),
            HttpStep::Request(_)
        ));
        // 2. Eclipse UUID
        assert!(matches!(
            m.step(
                HttpEvent::Response(HttpResponse::new(
                    200,
                    r#"[{"id":"7dcfc130344a47199fbe3176bc2075c6","name":"xknat"}]"#,
                    vec![]
                )),
                &settings,
                &mut backoff,
                &mut metrics,
                1_000
            ),
            HttpStep::Request(_)
        ));
        // 3. Mojang Profile (Eclipse UUID returns 500)
        assert!(matches!(
            m.step(
                HttpEvent::Response(HttpResponse::new(500, "", vec![])),
                &settings,
                &mut backoff,
                &mut metrics,
                1_000
            ),
            HttpStep::Request(_)
        ));
        // 4. Eclipse Profile (Mojang Profile succeeds)
        assert!(matches!(
            m.step(
                HttpEvent::Response(HttpResponse::new(
                    200,
                    r#"{"properties":[{"name":"textures","value":"v1","signature":"s1"}]}"#,
                    vec![]
                )),
                &settings,
                &mut backoff,
                &mut metrics,
                1_000
            ),
            HttpStep::Request(_)
        ));
        // 5. Ely.by Profile (Eclipse Profile empty)
        assert!(matches!(
            m.step(
                HttpEvent::Response(HttpResponse::new(200, r#"{"exists":false}"#, vec![])),
                &settings,
                &mut backoff,
                &mut metrics,
                1_000
            ),
            HttpStep::Request(_)
        ));
        // Done (Ely.by succeeds)
        let HttpStep::Done(resp) = m.step(
            HttpEvent::Response(HttpResponse::new(
                200,
                r#"{"properties":[{"name":"textures","value":"v2","signature":"s2"}]}"#,
                vec![],
            )),
            &settings,
            &mut backoff,
            &mut metrics,
            1_000,
        ) else {
            panic!("expected done");
        };

        assert_eq!(resp.results.len(), 5);
        assert_eq!(resp.total_count(ServiceCheckType::Uuid), 2);
        assert_eq!(resp.success_count(ServiceCheckType::Uuid), 1);
        assert_eq!(resp.total_count(ServiceCheckType::Profile), 3);
        assert_eq!(resp.success_count(ServiceCheckType::Profile), 2);
        assert!(!resp.all_fully_successful());
        assert!(!resp.min_one_service_unavailable());
        assert_eq!(
            resp.results[0].message,
            "Mojang <green>✔ xknat UUID: <aqua>7dcfc130-344a-4719-9fbe-3176bc2075c6"
        );
        assert_eq!(
            resp.results[1].message,
            "Eclipse <red>✘ Error getting UUID: Eclipse error: 500"
        );
        assert_eq!(
            resp.results[2].message,
            "Mojang <green>✔ 7dcfc130-344a-4719-9fbe-3176bc2075c6 Profile: <aqua>SkinProperty(value=v1, signature=s1)"
        );
        assert_eq!(
            resp.results[3].message,
            "Eclipse <red>✘ Error getting Profile"
        );
    }

    #[test]
    fn service_checker_with_no_connections_marks_offline() {
        let settings = MojangSettings {
            ely_by_enabled: false,
            no_connections: true,
            user_agent: plugin_user_agent("0.1.0"),
        };
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let xknat = Uuid::parse_str("7dcfc130-344a-4719-9fbe-3176bc2075c6").unwrap();
        let mut m = ServiceCheckerMachine::with_account("xknat", xknat);

        let HttpStep::Done(resp) = m.start(&settings, &mut backoff, &mut metrics, 1_000) else {
            panic!("expected immediate done when no_connections=true");
        };
        assert_eq!(resp.results.len(), 4);
        assert!(resp.min_one_service_unavailable());
        assert!(!resp.all_fully_successful());
    }
}
