use crate::application::ports::PdfEngine;
use crate::application::revisions::{self, Reference, Registry};
use crate::domain::job::design_paper;
use crate::domain::settings::PrintSettings;
use crate::domain::template::{record_from_json, PreflightIssue, Record, Template, MAX_RECORDS};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    preset: String,
    simulate: Option<bool>,
    revision: Option<String>,
    data: Value,
    header: Option<Value>,
    #[serde(default)]
    settings: PrintSettings,
}

pub enum Failure {
    Preset(revisions::Error),
    Invalid(BTreeMap<String, String>),
    Unavailable,
    Render,
}

fn invalid(path: &str, reason: &str) -> Failure {
    Failure::Invalid(BTreeMap::from([(path.into(), reason.into())]))
}

pub struct Simulation {
    pub reference: Reference,
    pub printer: Option<String>,
    pub media: String,
    design: Template,
    rows: Vec<Record>,
    header: Record,
}

impl Simulation {
    pub fn prepare(registry: &Registry, app: &str, input: Input) -> Result<Self, Failure> {
        if input.simulate == Some(false) {
            return Err(invalid("simulate", "Preview only supports simulation."));
        }
        if input.revision.as_ref().is_some_and(|hash| {
            hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }) {
            return Err(invalid("revision", "Use the SHA-256 returned by registration."));
        }
        input.settings.validate().map_err(|e| invalid("settings", &e))?;
        let (reference, preset) = registry
            .resolve(app, &input.preset, input.revision.as_deref(), None)
            .map_err(Failure::Preset)?;
        let design = preset.design.ok_or(Failure::Preset(revisions::Error::Missing))?;
        let header = input
            .header
            .as_ref()
            .map(record_from_json)
            .transpose()
            .map_err(|e| invalid("header", &e))?
            .unwrap_or_default();
        let data = input
            .data
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(&input.data));
        if data.is_empty() || data.len() > MAX_RECORDS {
            return Err(invalid("data", &format!("Send 1 to {MAX_RECORDS} records.")));
        }
        let rows = data
            .iter()
            .enumerate()
            .map(|(i, item)| record_from_json(item).map_err(|e| invalid(&format!("data[{i}]"), &e)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut fields = BTreeMap::new();
        for issue in design.preflight_issues(&rows, &header) {
            let (key, reason) = match issue {
                PreflightIssue::Required(i, field) => (format!("data[{i}].{field}"), "Required".into()),
                PreflightIssue::Barcode(i) => (format!("data[{i}]"), "Barcode must contain printable ASCII.".into()),
                PreflightIssue::Design(message) => ("preset".into(), message),
            };
            fields.insert(key, reason);
        }
        if !fields.is_empty() {
            return Err(Failure::Invalid(fields));
        }
        Ok(Self {
            reference,
            printer: input.settings.printer,
            media: design_paper(&design).to_string(),
            design,
            rows,
            header,
        })
    }

    pub(super) fn into_document(self) -> crate::domain::job::Document {
        crate::domain::job::Document::Data {
            records: self.rows,
            header: self.header,
        }
    }

    pub fn records(&self) -> usize {
        self.rows.len()
    }

    pub fn render(&self, engine: &dyn PdfEngine) -> Result<Vec<u8>, Failure> {
        engine.engine_status().map_err(|_| Failure::Unavailable)?;
        engine
            .preview_pdf(&self.design, &self.rows, &self.header)
            .map_err(|_| Failure::Render)
    }
}
