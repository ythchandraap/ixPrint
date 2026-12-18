use super::ports::{JobBinding, JobLookup, OperationState, StoredJob};
use super::{
    job_service,
    simulation::{Failure, Simulation},
    state::AppState,
};
use crate::domain::{
    job::{Document, JobError, JobRequest},
    preset::Preset,
    settings::{JobSettings, PrintSettings},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub struct Upload(pub PathBuf);
impl Drop for Upload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub enum Input {
    Label(Value),
    Pdf(Upload, String, Value),
}

pub enum Error {
    Invalid,
    UnsafeFallback,
    Missing,
    Conflict,
    Unknown(String),
    Expired,
    Unavailable,
    Validation(Failure),
    Failed(String),
    Busy,
}

pub struct Outcome {
    pub id: String,
    pub status: &'static str,
    pub printer: Option<String>,
    pub replayed: bool,
}

fn hash(value: &Value) -> String {
    format!("{:x}", Sha256::digest(value.to_string().as_bytes()))
}

fn key_hash(app: &str, key: &str) -> String {
    hash(&json!([app, key]))
}

fn replay(state: &AppState, job: StoredJob, expected: Option<&str>) -> Result<Outcome, Error> {
    let StoredJob::Current {
        id,
        fingerprint,
        state: operation,
    } = job
    else {
        return Err(Error::Expired);
    };
    if expected.is_some_and(|f| f != fingerprint) {
        return Err(Error::Conflict);
    }
    let mut printer = None;
    let status = match operation {
        OperationState::Reserved | OperationState::Submitting => "processing",
        OperationState::Unknown => "unknown",
        OperationState::Finished => match state.history.find(&id) {
            Some(entry) if entry.success => {
                printer = Some(entry.printer);
                "submitted"
            }
            Some(entry) if entry.error_code.as_deref() != Some("outcome_unknown") => "failed",
            _ => "unknown",
        },
    };
    if expected.is_some() {
        match status {
            "unknown" => return Err(Error::Unknown(id)),
            "failed" => return Err(Error::Failed(id)),
            _ => {}
        }
    }
    Ok(Outcome {
        id,
        status,
        printer,
        replayed: true,
    })
}

pub fn lookup(state: &AppState, app: &str, query: JobLookup<'_>) -> Result<Outcome, Error> {
    let digest;
    let query = match query {
        JobLookup::Key(key) => {
            digest = key_hash(app, key);
            JobLookup::Key(&digest)
        }
        JobLookup::Id(id) => JobLookup::Id(id),
    };
    let job = state
        .idempotency
        .lookup_bound(&hash(&json!(app)), query)
        .map_err(|_| Error::Unavailable)?
        .ok_or(Error::Missing)?;
    replay(state, job, None)
}

fn settings(body: &Value) -> Result<PrintSettings, Error> {
    let Some(raw) = body.get("settings") else {
        return Ok(PrintSettings::default());
    };
    let fields = raw.as_object().ok_or(Error::Invalid)?;
    if fields.iter().any(|(key, v)| match key.as_str() {
        "printer" => v.as_str().is_none_or(|s| s.trim().is_empty()),
        "copies" => v.as_u64().is_none_or(|n| !(1..=999).contains(&n)),
        "paper" => !v.is_string(),
        _ => true,
    }) {
        return Err(Error::Invalid);
    }
    serde_json::from_value(raw.clone()).map_err(|_| Error::Invalid)
}

pub fn submit(state: &AppState, app: &str, key: &str, input: Input) -> Result<Outcome, Error> {
    let owner = hash(&json!(app));
    let key = key_hash(app, key);
    let fingerprint = match &input {
        Input::Label(body) => hash(&json!(["label", body])),
        Input::Pdf(_, digest, metadata) => hash(&json!(["pdf", digest, metadata])),
    };
    let existing = || {
        state
            .idempotency
            .lookup_bound(&owner, JobLookup::Key(&key))
            .map_err(|_| Error::Unavailable)
    };
    if let Some(job) = existing()? {
        return replay(state, job, Some(&fingerprint));
    }
    let _guard = state.in_flight.acquire(app).ok_or(Error::Busy)?;
    let (document, preset, name, revision, requested, history_input) = match &input {
        Input::Label(body) => {
            if body.get("simulate").is_some() {
                return Err(Error::Invalid);
            }
            let requested = settings(body)?;
            let sim = Simulation::prepare(
                &state.revisions,
                app,
                serde_json::from_value(body.clone()).map_err(|_| Error::Invalid)?,
            )
            .map_err(Error::Validation)?;
            let name = sim.reference.preset.clone();
            let revision = sim.reference.revision.clone();
            let config = state.config.get();
            let (_, preset) = state
                .revisions
                .resolve(app, &name, Some(&revision), config.presets.get(&name))
                .map_err(|e| Error::Validation(Failure::Preset(e)))?;
            (
                sim.into_document(),
                preset,
                Some(name),
                Some(revision),
                requested,
                Some(body.clone()),
            )
        }
        Input::Pdf(file, _, metadata) => {
            if !metadata
                .as_object()
                .is_some_and(|m| m.keys().all(|k| k == "settings" || k == "expected_pages"))
            {
                return Err(Error::Invalid);
            }
            let requested = settings(metadata)?;
            if let Some(count) = metadata.get("expected_pages") {
                let count = count.as_u64().filter(|n| (1..=500).contains(n)).ok_or(Error::Invalid)?;
                let printer = requested.printer.as_ref().ok_or(Error::Invalid)?;
                let (width, height) = requested
                    .paper
                    .as_ref()
                    .and_then(|paper| paper.size_mm())
                    .ok_or(Error::Invalid)?;
                if !state
                    .printer_gateway
                    .list_printers()
                    .iter()
                    .any(|p| p.name == *printer && matches!(p.status.as_str(), "Normal" | "Printing" | "Ready"))
                {
                    return Err(Error::UnsafeFallback);
                }
                let pages = state
                    .pdf_engine
                    .page_sizes(&file.0)
                    .map_err(|_| Error::UnsafeFallback)?;
                if pages.len() as u64 != count
                    || !pages.iter().all(|page| {
                        let (w, h) = page.dimensions_mm();
                        (width - w).abs() <= 0.5 && (height - h).abs() <= 0.5
                    })
                {
                    return Err(Error::UnsafeFallback);
                }
            }
            (
                Document::File(file.0.clone()),
                Preset::default(),
                None,
                None,
                requested,
                None,
            )
        }
    };
    let mut effective = preset.settings.overlay(&requested);
    let printer = effective
        .printer
        .clone()
        .or_else(|| state.default_printer())
        .ok_or(Error::Invalid)?;
    effective.printer = Some(printer.clone());
    effective.validate().map_err(|_| Error::Invalid)?;
    if let Some(design) = &preset.design {
        crate::domain::job::design_settings(&mut effective, design, false);
    }
    let binding = JobBinding {
        owner: owner.clone(),
        revision,
        settings_hash: hash(&json!(JobSettings::resolve(&effective, printer))),
        created: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Unavailable)?
            .as_secs(),
    };
    let id = uuid::Uuid::new_v4().to_string();
    if !state
        .idempotency
        .reserve_bound(&key, &fingerprint, &id, binding)
        .map_err(|_| Error::Unavailable)?
    {
        return replay(state, existing()?.ok_or(Error::Unavailable)?, Some(&fingerprint));
    }
    let request = JobRequest {
        job_id: Some(id.clone()),
        document,
        history_input,
        file_name: if name.is_some() { "label.json" } else { "document.pdf" }.into(),
        settings: effective,
        preset: name,
        source: "http",
        client: None,
        token: Some(app.into()),
        hop: false,
    };
    match job_service::run_local(state, request, preset) {
        Ok(result) => Ok(Outcome {
            id,
            printer: Some(result.printer),
            status: "submitted",
            replayed: false,
        }),
        Err(JobError::OutcomeUnknown { .. }) => Err(Error::Unknown(id)),
        Err(_) => Err(Error::Failed(id)),
    }
}
