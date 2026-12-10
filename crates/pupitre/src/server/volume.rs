// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folder model that the server keeps (2.7, 2.17, 2.19, 2.30): the load at start, the poll,
//! the verdicts of the analysis of part 9 and the refused files.
//!
//! The server holds the last good model of the volume for the page. A run never uses this model:
//! the runner reads the bytes again (4.8). A rescan or a poll that finds a folder above a limit of
//! 2.30 keeps the last good model and writes a log event. The model is one value that a poll
//! replaces as a whole, so a reader never sees a half change.

use std::collections::BTreeSet;
use std::sync::{Arc, PoisonError, RwLock};

use pupitre_core::analysis::{self, AnalysisConfig};
use pupitre_core::folder::model::{FileEntry, FileMap, FolderError, FolderLimits, FolderModel, Layout, RefusedFile};
use pupitre_core::folder::{self};
use pupitre_core::log_event::LogEvent;
use pupitre_store::types::{Marks, Rejected};
use pupitre_store::volume::{merge_rejected, refused_files};
use pupitre_store::{AnyFileStore, FileStore, StoreError};
use tokio::sync::Mutex;

use super::log::Logger;

/// One state of the model. The server replaces it as a whole.
#[derive(Debug)]
pub struct Snapshot {
    /// The current files, with their classes (2.3).
    pub files: FileMap,
    /// The model of the folder, with the refused files (2.7).
    pub model: FolderModel,
    /// The revision of the volume (2.17, 2.19).
    pub revision: u64,
    /// True after a good load. A model that never loaded is empty.
    pub loaded: bool,
    /// The key of the limit that the folder passes, when the last read found one (2.30).
    pub over_limit: Option<&'static str>,
}

impl Snapshot {
    fn empty(layout: &Layout) -> Snapshot {
        Snapshot {
            files: FileMap::new(layout.clone()),
            model: FolderModel::default(),
            revision: 0,
            loaded: false,
            over_limit: None,
        }
    }

    /// The paths of the refused files and the ids of the rules that refuse each one.
    pub fn refused_rules(&self) -> Vec<(String, Vec<String>)> {
        self.model
            .refused
            .iter()
            .map(|r| {
                let rules: BTreeSet<&str> = r.problems.iter().map(|p| p.rule.as_str()).collect();
                (r.path.clone(), rules.into_iter().map(str::to_string).collect())
            })
            .collect()
    }
}

#[derive(Debug)]
struct Work {
    marks: Option<Marks>,
    files: FileMap,
    rejected: Vec<Rejected>,
}

/// The model of the volume with its poll.
#[derive(Debug)]
pub struct Volume {
    id: String,
    layout: Layout,
    limits: FolderLimits,
    analysis: AnalysisConfig,
    current: RwLock<Arc<Snapshot>>,
    work: Mutex<Work>,
}

/// The verdict of a read of the files: a model, or the limit that the folder passes.
fn build(
    files: &FileMap,
    rejected: &[Rejected],
    limits: &FolderLimits,
    config: &AnalysisConfig,
    previous: &Snapshot,
) -> Result<FolderModel, FolderError> {
    let mut model = folder::read(files, limits)?;
    let verdict = analysis::analyse(files, config, limits);
    for (path, problems) in verdict.problems {
        match model.refused.iter_mut().find(|r| r.path == path.as_str()) {
            Some(existing) => {
                for p in problems {
                    if !existing.problems.contains(&p) {
                        existing.problems.push(p);
                    }
                }
            }
            None => model.refused.push(RefusedFile { path: path.as_str().to_string(), problems, stale: false }),
        }
    }
    merge_rejected(&mut model, rejected);
    for r in &mut model.refused {
        r.problems.sort_by_key(|p| p.line);
    }
    model.refused.sort_by(|a, b| a.path.cmp(&b.path));
    // A file that was good and is refused now keeps a stale mark (2.7). The file stays in the
    // map of the files with its new bytes. The server keeps no copy of the old bytes.
    let was_refused: BTreeSet<&str> = previous.model.refused.iter().map(|r| r.path.as_str()).collect();
    let was_stale: BTreeSet<&str> =
        previous.model.refused.iter().filter(|r| r.stale).map(|r| r.path.as_str()).collect();
    for r in &mut model.refused {
        let existed = files.iter().any(|f| f.path.as_str() == r.path) && previous.loaded;
        let in_previous = previous.files.iter().any(|f| f.path.as_str() == r.path);
        r.stale =
            existed && in_previous && (!was_refused.contains(r.path.as_str()) || was_stale.contains(r.path.as_str()));
    }
    Ok(model)
}

/// The id of the rule of 9.3 of the first problem of a rejected file (6.30). The model holds the
/// problems of the file in the order of their lines. The text of a refused file that the model
/// does not list never happens, but the store maps each reason to a rule too, so the function falls
/// back to it.
fn first_rule(model: &FolderModel, rejected: &Rejected) -> String {
    let listed = model.refused.iter().find(|r| r.path == rejected.path).and_then(|r| r.problems.first());
    let fallback =
        || refused_files(std::slice::from_ref(rejected)).into_iter().next().and_then(|r| r.problems.into_iter().next());
    listed.cloned().or_else(fallback).map(|p| p.rule).unwrap_or_default()
}

impl Volume {
    /// Make an empty model: not loaded.
    pub fn new(id: &str, layout: Layout, limits: FolderLimits, analysis: AnalysisConfig) -> Volume {
        let empty = Snapshot::empty(&layout);
        Volume {
            id: id.to_string(),
            work: Mutex::new(Work { marks: None, files: FileMap::new(layout.clone()), rejected: Vec::new() }),
            layout,
            limits,
            analysis,
            current: RwLock::new(Arc::new(empty)),
        }
    }

    /// The id of the volume.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The layout keys of the volume.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The current state. The caller reads it with no lock.
    pub fn current(&self) -> Arc<Snapshot> {
        self.current.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The current model of the folder (one read, for the options route and the tree).
    pub fn model(&self) -> FolderModel {
        self.current().model.clone()
    }

    /// True when the model is loaded and the last read found no limit above (5.27, check `volume`).
    pub fn is_ready(&self) -> bool {
        let c = self.current();
        c.loaded && c.over_limit.is_none()
    }

    /// The key of the limit that the folder passes now, when it does (2.30). A write then gives
    /// `store_over_limit`.
    pub fn over_limit(&self) -> Option<&'static str> {
        self.current().over_limit
    }

    fn publish(&self, snapshot: Snapshot) {
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(snapshot);
    }

    fn set_over_limit(&self, limit: Option<&'static str>) {
        let old = self.current();
        let next = Snapshot {
            files: old.files.clone(),
            model: old.model.clone(),
            revision: old.revision,
            loaded: old.loaded,
            over_limit: limit,
        };
        self.publish(next);
    }

    /// Load the model from the store (2.30). A folder above a limit gives a model with no file,
    /// `over_limit` set and the error `FolderError`: the caller stops the start in the profile
    /// `volume` and goes on in the profile `postgres`. A store that does not answer gives its error.
    pub async fn load(&self, store: &AnyFileStore, log: &Logger) -> Result<Option<FolderError>, StoreError> {
        let loaded = store.load().await?;
        let mut work = self.work.lock().await;
        let mut files = FileMap::new(self.layout.clone());
        for f in loaded.files {
            let class = folder::classify(&f.path, &f.bytes, &self.layout);
            files.insert(FileEntry { path: f.path, bytes: f.bytes, etag: f.etag, class });
        }
        work.files = files;
        work.rejected = loaded.rejected;
        work.marks = Some(loaded.marks);
        let previous = self.current();
        match build(&work.files, &work.rejected, &self.limits, &self.analysis, &previous) {
            Ok(model) => {
                self.publish(Snapshot {
                    files: work.files.clone(),
                    model,
                    revision: loaded.revision,
                    loaded: true,
                    over_limit: None,
                });
                Ok(None)
            }
            Err(e) => {
                let FolderError::OverLimit { limit, .. } = &e;
                log.log(&LogEvent::VolumeLimitExceeded { volume: self.id.clone(), limit: (*limit).to_string() }, None);
                self.publish(Snapshot {
                    files: FileMap::new(self.layout.clone()),
                    model: FolderModel::default(),
                    revision: loaded.revision,
                    loaded: true,
                    over_limit: Some(limit),
                });
                Ok(Some(e))
            }
        }
    }

    /// Poll the store and apply the changes (2.17, 2.19). A model that never loaded loads again.
    /// A poll that finds a folder above a limit keeps the last good model and writes
    /// `volume.limit_exceeded`. The function writes `file.changed` and `volume.rescan_rejected`
    /// for each change.
    pub async fn refresh(&self, store: &AnyFileStore, log: &Logger) -> Result<(), StoreError> {
        let never_loaded = {
            let work = self.work.lock().await;
            work.marks.is_none() || !self.current().loaded
        };
        if never_loaded {
            self.load(store, log).await?;
            return Ok(());
        }
        let marks = { self.work.lock().await.marks.clone() };
        let Some(marks) = marks else { return Ok(()) };
        let changes = match store.poll(&marks).await {
            Ok(c) => c,
            // The scan found the folder above a limit (2.30): keep the last good model, mark the
            // volume and write the line. A write then gives `store_over_limit` (5.4).
            Err(StoreError::LimitExceeded { limit, .. }) => {
                if self.current().over_limit != Some(limit) {
                    log.log(&LogEvent::VolumeLimitExceeded { volume: self.id.clone(), limit: limit.to_string() }, None);
                }
                self.set_over_limit(Some(limit));
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let mut work = self.work.lock().await;
        let was_over_limit = self.current().over_limit.is_some();
        let mut changed_paths: Vec<String> = Vec::new();
        let mut next_files = work.files.clone();
        for f in &changes.changed {
            let unchanged = next_files.get(&f.path).is_some_and(|e| e.etag == f.etag);
            if !unchanged {
                changed_paths.push(f.path.as_str().to_string());
            }
            let class = folder::classify(&f.path, &f.bytes, &self.layout);
            next_files.insert(FileEntry { path: f.path.clone(), bytes: f.bytes.clone(), etag: f.etag, class });
        }
        if !changes.removed.is_empty() {
            let removed: BTreeSet<&str> = changes.removed.iter().map(|p| p.as_str()).collect();
            let mut kept = FileMap::new(self.layout.clone());
            for e in next_files.iter() {
                if !removed.contains(e.path.as_str()) {
                    kept.insert(e.clone());
                }
            }
            changed_paths.extend(changes.removed.iter().map(|p| p.as_str().to_string()));
            next_files = kept;
        }
        let rejected_changed = changes.rejected != work.rejected;
        let nothing = changed_paths.is_empty() && !rejected_changed;
        work.marks = Some(changes.marks);
        if nothing && !was_over_limit {
            return Ok(());
        }
        let previous = self.current();
        let new_rejected = changes.rejected;
        match build(&next_files, &new_rejected, &self.limits, &self.analysis, &previous) {
            Ok(model) => {
                for path in &changed_paths {
                    log.log(&LogEvent::FileChanged { volume: self.id.clone(), path: path.clone() }, None);
                }
                for r in &new_rejected {
                    if !work.rejected.contains(r) {
                        log.log(
                            &LogEvent::VolumeRescanRejected {
                                volume: self.id.clone(),
                                path: r.path.clone(),
                                reason: first_rule(&model, r),
                            },
                            None,
                        );
                    }
                }
                work.files = next_files.clone();
                work.rejected = new_rejected;
                self.publish(Snapshot {
                    files: next_files,
                    model,
                    revision: changes.revision,
                    loaded: true,
                    over_limit: None,
                });
            }
            Err(e) => {
                let FolderError::OverLimit { limit, .. } = &e;
                if !was_over_limit {
                    log.log(
                        &LogEvent::VolumeLimitExceeded { volume: self.id.clone(), limit: (*limit).to_string() },
                        None,
                    );
                }
                // The files of the work stay the new files, so the next poll sees the change that
                // the operator makes. The last good model stays for the page.
                work.files = next_files;
                work.rejected = new_rejected;
                self.set_over_limit(Some(limit));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pupitre_core::problem::Problem;
    use pupitre_store::types::RejectReason;

    fn rejected(path: &str, reason: RejectReason) -> Rejected {
        Rejected { path: path.to_owned(), reason }
    }

    fn problem(rule: &str, line: u32) -> Problem {
        Problem {
            file: "playbooks/a.yml".to_owned(),
            line,
            rule: rule.to_owned(),
            title: "t".to_owned(),
            change: "c".to_owned(),
        }
    }

    /// 6.30: `reason` of `volume.rescan_rejected` is the id of the rule of 9.3 of the first problem of the file.
    #[test]
    fn p6_30_the_reason_is_the_rule_of_the_first_problem_of_the_file() {
        let mut model = FolderModel::default();
        model.refused.push(RefusedFile {
            path: "playbooks/a.yml".to_owned(),
            problems: vec![problem("F3", 1), problem("A2", 4)],
            stale: false,
        });
        assert_eq!(first_rule(&model, &rejected("playbooks/a.yml", RejectReason::NotRegular)), "F3");
    }

    /// 6.30: a file that the model does not list gets the rule that the store maps to the reason.
    #[test]
    fn p6_30_the_store_maps_each_reason_to_a_rule_when_the_model_has_no_entry() {
        let model = FolderModel::default();
        for (reason, rule) in [
            (RejectReason::NotRegular, "F1"),
            (RejectReason::LinkCount, "F1"),
            (RejectReason::TooLarge, "F3"),
            (RejectReason::BadName, "F4"),
            (RejectReason::TooDeep, "F4"),
        ] {
            assert_eq!(first_rule(&model, &rejected("x/y", reason)), rule, "{reason:?}");
        }
    }
}
