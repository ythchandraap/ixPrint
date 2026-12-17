//! OS printer adapter dispatch and platform-neutral printer operations.

use crate::application::ports::PrinterGateway;
use crate::domain::layout::Sheet;
use crate::domain::printer::{Capabilities, DeviceOptions, JobState, JobStatus, Printer, PrinterQueue};
use std::path::Path;

pub mod admin;
#[cfg(not(windows))]
#[path = "admin_cups.rs"]
mod admin_cups;
#[cfg(windows)]
#[path = "admin_windows.rs"]
mod admin_windows;
#[cfg(not(windows))]
mod cups;
#[cfg(not(windows))]
use self::cups as backend;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as backend;

/// Interprets the native Windows `EndDoc` result without claiming physical output.
#[cfg(any(windows, test))]
pub(super) fn check_end_doc(result: i32) -> Result<(), String> {
    if result > 0 {
        Ok(())
    } else {
        Err("Printer driver failed to finalize the print job".into())
    }
}

#[cfg(any(windows, test))]
fn check_driver_media(sheet: &Sheet, width_mm: f32, height_mm: f32) -> Result<(), String> {
    use crate::domain::settings::pt_to_mm;
    let (w, h) = (pt_to_mm(sheet.width_pt), pt_to_mm(sheet.height_pt));
    if (width_mm - w).abs() <= 0.5 && (height_mm - h).abs() <= 0.5 {
        return Ok(());
    }
    Err(format!(
        "Requested {w:.1} × {h:.1} mm, but the driver selected {width_mm:.1} × {height_mm:.1} mm. Check the paper size in Printer Preferences."
    ))
}

#[cfg(test)]
mod tests {
    use super::{check_driver_media, check_end_doc, Sheet};
    use crate::domain::settings::mm_to_pt;

    #[test]
    fn driver_media_preserves_feed_direction_and_allows_rounding() {
        let label = Sheet {
            width_pt: mm_to_pt(60.0),
            height_pt: mm_to_pt(40.0),
        };
        assert!(check_driver_media(&label, 59.9, 40.1).is_ok());
        assert!(check_driver_media(&label, 40.0, 60.0).is_err());
        assert!(check_driver_media(&label, 210.0, 297.0).is_err());
        assert!(check_driver_media(&label, 0.0, 0.0).is_err());
    }

    #[test]
    fn end_doc_positive_result_is_accepted() {
        assert!(check_end_doc(1).is_ok());
    }

    #[test]
    fn end_doc_zero_or_negative_result_is_failure() {
        assert!(check_end_doc(0).is_err());
        assert!(check_end_doc(-1).is_err());
    }
}

pub fn queue(printer: &str) -> Result<PrinterQueue, String> {
    backend::queue(printer)
}

pub fn cancel(printer: &str, spooler_job: &str) -> Result<(), String> {
    backend::cancel(printer, spooler_job)
}

pub fn job_status(printer: &str, spooler_job: &str) -> Result<JobStatus, String> {
    let q = queue(printer)?;
    let (state, position, message) = match q.jobs.iter().find(|j| j.id == spooler_job) {
        Some(job) => {
            // A printer problem (paper out, offline) blocks every job in its queue.
            // Messages while printing ("Finished page 1.") are progress, not problems.
            let printer_problem = matches!(q.status.as_str(), "Error" | "Offline");
            let state = if job.state != JobState::Paused && printer_problem {
                JobState::Error
            } else {
                job.state
            };
            (
                state,
                Some(job.position),
                job.message.clone().or_else(|| q.message.clone()),
            )
        }
        None if backend::was_completed(printer, spooler_job) => (JobState::Completed, None, None),
        None => (JobState::Gone, None, None),
    };
    Ok(JobStatus {
        state,
        position,
        ahead: position.map(|p| p.saturating_sub(1)),
        message,
        printer_status: q.status,
        printer_message: q.message,
    })
}

pub fn list_printers() -> Vec<Printer> {
    let default = os_default_printer();
    let mut printers = backend::list_printers();
    for p in &mut printers {
        p.os_default = default.as_deref() == Some(p.name.as_str());
    }
    printers
}

pub fn os_default_printer() -> Option<String> {
    backend::os_default_printer()
}

pub fn capabilities(printer: &str) -> Result<Capabilities, String> {
    backend::capabilities(printer)
}

/// Portrait size of the paper currently loaded/configured, falling back to A4.
pub fn default_paper_mm(printer: &str) -> (f32, f32) {
    capabilities(printer)
        .ok()
        .and_then(|c| c.default_paper)
        .map(|p| (p.width_mm.min(p.height_mm), p.width_mm.max(p.height_mm)))
        .unwrap_or((210.0, 297.0))
}

/// Sends the print-ready PDF at `pdf` to `printer`. Returns the spooler's job
/// reference when it gives one.
pub fn print(printer: &str, pdf: &Path, sheets: &[Sheet], options: &DeviceOptions) -> Result<Option<String>, String> {
    backend::print(printer, pdf, sheets, options)
}

#[derive(Default)]
pub struct LocalPrinterGateway;

impl PrinterGateway for LocalPrinterGateway {
    fn list_printers(&self) -> Vec<Printer> {
        list_printers()
    }

    fn os_default_printer(&self) -> Option<String> {
        os_default_printer()
    }

    fn capabilities(&self, printer: &str) -> Result<Capabilities, String> {
        capabilities(printer)
    }

    fn default_paper_mm(&self, printer: &str) -> (f32, f32) {
        default_paper_mm(printer)
    }

    fn print(
        &self,
        printer: &str,
        pdf: &Path,
        sheets: &[Sheet],
        options: &DeviceOptions,
    ) -> Result<Option<String>, String> {
        print(printer, pdf, sheets, options)
    }

    fn queue(&self, printer: &str) -> Result<PrinterQueue, String> {
        queue(printer)
    }

    fn job_status(&self, printer: &str, spooler_job: &str) -> Result<JobStatus, String> {
        job_status(printer, spooler_job)
    }

    fn cancel(&self, printer: &str, spooler_job: &str) -> Result<(), String> {
        cancel(printer, spooler_job)
    }
}

#[cfg(test)]
mod live_probe {
    #[test]
    #[ignore]
    fn show_local_printers() {
        for p in super::list_printers() {
            println!("{:?}", p);
            match super::capabilities(&p.name) {
                Ok(c) => println!(
                    "  papers={} default={:?} trays={:?} duplex={} color={}",
                    c.papers.len(),
                    c.default_paper,
                    c.trays,
                    c.duplex,
                    c.color
                ),
                Err(e) => println!("  caps error: {}", e),
            }
            println!("  default_paper_mm={:?}", super::default_paper_mm(&p.name));
        }
        println!("os default: {:?}", super::os_default_printer());
        for p in super::list_printers() {
            println!(
                "queue {}: {:?}",
                p.name,
                super::queue(&p.name).map(|q| (q.status, q.message, q.jobs.len()))
            );
        }
        if let Ok(job) = std::env::var("ixPrint_PROBE_JOB") {
            let (printer, id) = job.split_once('|').unwrap();
            println!("job {}: {:?}", id, super::job_status(printer, id));
        }
    }
}

#[cfg(test)]
#[path = "job_tests.rs"]
mod job_tests;
