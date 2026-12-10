// SPDX-License-Identifier: MIT OR Apache-2.0
//! The outline of a playbook (10.8): the strict reader of the output of the helper, the writer of
//! the canonical form, and the checks of 10.4.
//!
//! The reader runs on bytes that a program wrote in a sandbox. It trusts nothing: it checks the
//! size, the strict JSON rules of 2.10, the canonical form of 2.4, the closed members and enums of
//! 10.8, and the counts of 10.23. [`check_copy`] checks the output against the files of the copy.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::types::{
    Define, DefineHow, FactsMode, Include, Outline, OutlineStatus, PathSeg, Play, SetSource, SetValue, SetVar, Step,
    StepFlag, StepKey, Unknown, UnknownReason, Use, ValueKind, VarSet,
};
use crate::etag::parse_hex32;
use crate::folder::model::{FileMap, RelPath};
use crate::json::{self, Json, Members, ReadLimits};

/// The value of the member `format` of an outline (10.8).
pub const OUTLINE_FORMAT: i64 = 1;

/// The most levels of a path inside a value (10.8).
pub const MAX_VALUE_PATH_DEPTH: usize = 8;

/// The bounds of 10.23 that the reader applies, and the depth of a path of the copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutlineBounds {
    /// `runner.plan.max_bytes`: the bytes of the outline.
    pub max_bytes: u64,
    /// `runner.plan.max_files`: the entries of the member `files`.
    pub max_files: u32,
    /// `runner.plan.max_steps`: the steps and handlers of all plays.
    pub max_steps: u32,
    /// `runner.plan.max_uses_per_step`: the uses of one step.
    pub max_uses_per_step: u32,
    /// `limits.max_file_depth` (6.14): the segments of a path.
    pub max_file_depth: usize,
}

/// A bound of 10.23 that an outline went over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// `runner.plan.max_bytes`
    MaxBytes,
    /// `runner.plan.max_files`
    MaxFiles,
    /// `runner.plan.max_steps`
    MaxSteps,
    /// `runner.plan.max_uses_per_step`
    MaxUsesPerStep,
}

impl Limit {
    /// The key of the configuration (10.20).
    pub fn key(self) -> &'static str {
        match self {
            Limit::MaxBytes => "runner.plan.max_bytes",
            Limit::MaxFiles => "runner.plan.max_files",
            Limit::MaxSteps => "runner.plan.max_steps",
            Limit::MaxUsesPerStep => "runner.plan.max_uses_per_step",
        }
    }
}

impl Limit {
    /// The bound of a key of the configuration, or `None` for a key that 10.23 does not name.
    pub fn from_key(key: &str) -> Option<Limit> {
        [Limit::MaxBytes, Limit::MaxFiles, Limit::MaxSteps, Limit::MaxUsesPerStep].into_iter().find(|l| l.key() == key)
    }
}

/// Why the output of the helper is refused (10.4, 10.20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutlineError {
    /// The outline is above a bound of 10.23: the reason `limit`.
    Limit(Limit),
    /// The text is not valid JSON by the rules of 2.10: the reason `invalid_output`.
    Json(json::JsonError),
    /// The bytes are not the canonical form of the value (2.4).
    NotCanonical(usize),
    /// A member or a value breaks a closed form of 10.8. The text names the place and the rule.
    Form(String),
    /// A path or a hash is not in the copy (10.4 steps 3 and 4). The text names it.
    Copy(String),
}

impl fmt::Display for OutlineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OutlineError::Limit(limit) => write!(f, "the outline is above {}", limit.key()),
            OutlineError::Json(e) => write!(f, "the outline is not valid JSON: {e}"),
            OutlineError::NotCanonical(at) => {
                write!(f, "the outline is not in the canonical form: first difference at byte {at}")
            }
            OutlineError::Form(text) | OutlineError::Copy(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for OutlineError {}

type R<T> = Result<T, OutlineError>;

fn form<T>(at: &str, rule: impl fmt::Display) -> R<T> {
    Err(OutlineError::Form(format!("outline{at}: {rule}")))
}

// ----------------------------------------------------------------------------------------------
// The reader

/// Read the output of the helper: the bytes of `plan.json` (10.4). The checks run in the order of
/// 10.4: the size, the strict JSON reader and the canonical form, then the closed forms of 10.8 with
/// the counts of 10.23. The check against the copy is [`check_copy`].
pub fn parse_outline(bytes: &[u8], bounds: &OutlineBounds) -> R<Outline> {
    if u64::try_from(bytes.len()).map_or(true, |n| n > bounds.max_bytes) {
        return Err(OutlineError::Limit(Limit::MaxBytes));
    }
    let max = usize::try_from(bounds.max_bytes).unwrap_or(usize::MAX);
    let value = json::parse(bytes, ReadLimits::bytes(max)).map_err(OutlineError::Json)?;
    if let Some(at) = json::canonical_difference(bytes, &value) {
        return Err(OutlineError::NotCanonical(at));
    }
    from_json(&value, bounds)
}

/// A reader of the members of a closed object, with the place for an error text.
struct Obj {
    at: String,
    members: Members,
}

impl Obj {
    fn open(value: &Json, at: &str) -> R<Obj> {
        let members = Members::of(value).map_err(|e| OutlineError::Form(format!("outline{at}: {e}")))?;
        Ok(Obj { at: at.to_string(), members })
    }

    fn req(&mut self, name: &str) -> R<Json> {
        match self.members.take(name) {
            Some(v) => Ok(v),
            None => form(&format!("{}.{name}", self.at), "the member is missing"),
        }
    }

    fn opt(&mut self, name: &str) -> Option<Json> {
        self.members.take(name)
    }

    fn place(&self, name: &str) -> String {
        format!("{}.{name}", self.at)
    }

    fn text(&mut self, name: &str) -> R<String> {
        let at = self.place(name);
        match self.req(name)? {
            Json::Str(s) => Ok(s),
            other => form(&at, format!("expected a text, found {}", other.type_name())),
        }
    }

    fn number(&mut self, name: &str) -> R<u32> {
        let at = self.place(name);
        let v = self.req(name)?;
        number_of(&v, &at)
    }

    fn flag(&mut self, name: &str) -> R<bool> {
        let at = self.place(name);
        match self.req(name)? {
            Json::Bool(b) => Ok(b),
            other => form(&at, format!("expected a boolean, found {}", other.type_name())),
        }
    }

    fn opt_flag(&mut self, name: &str) -> R<bool> {
        let at = self.place(name);
        match self.opt(name) {
            None => Ok(false),
            // The writer omits a false member (10.8): `false` is not the canonical form.
            Some(Json::Bool(true)) => Ok(true),
            Some(other) => form(&at, format!("expected true or no member, found {}", other.type_name())),
        }
    }

    fn array(&mut self, name: &str) -> R<Vec<Json>> {
        let at = self.place(name);
        match self.req(name)? {
            Json::Arr(items) => Ok(items),
            other => form(&at, format!("expected an array, found {}", other.type_name())),
        }
    }

    fn done(self) -> R<()> {
        match self.members.finish().first() {
            Some(extra) => form(&format!("{}.{extra}", self.at), "the member is not known"),
            None => Ok(()),
        }
    }
}

fn number_of(value: &Json, at: &str) -> R<u32> {
    match value.as_u64().and_then(|n| u32::try_from(n).ok()) {
        Some(n) => Ok(n),
        None => form(at, format!("expected an integer from 0 to 4294967295, found {}", value.type_name())),
    }
}

fn text_of(value: &Json, at: &str) -> R<String> {
    match value {
        Json::Str(s) => Ok(s.clone()),
        other => form(at, format!("expected a text, found {}", other.type_name())),
    }
}

fn texts(items: Vec<Json>, at: &str) -> R<Vec<String>> {
    items.iter().enumerate().map(|(i, v)| text_of(v, &format!("{at}[{i}]"))).collect()
}

fn named<T>(value: &str, at: &str, what: &str, find: fn(&str) -> Option<T>) -> R<T> {
    match find(value) {
        Some(v) => Ok(v),
        None => form(at, format!("{value:?} is not {what}")),
    }
}

fn path_of(text: &str, at: &str, bounds: &OutlineBounds) -> R<RelPath> {
    RelPath::parse(text, bounds.max_file_depth)
        .map_err(|_| OutlineError::Form(format!("outline{at}: {text:?} is not a path of 10.8")))
}

fn sorted_unique(items: &[String], at: &str) -> R<()> {
    if items.windows(2).any(|w| w[0].as_bytes() >= w[1].as_bytes()) {
        return form(at, "expected the items in byte order, with no duplicate");
    }
    Ok(())
}

fn path_segments(items: Vec<Json>, at: &str) -> R<Vec<PathSeg>> {
    items
        .iter()
        .enumerate()
        .map(|(i, v)| match v {
            Json::Str(s) => Ok(PathSeg::Name(s.clone())),
            Json::Int(_) => number_of(v, &format!("{at}[{i}]")).map(PathSeg::Index),
            other => form(&format!("{at}[{i}]"), format!("expected a text or an integer, found {}", other.type_name())),
        })
        .collect()
}

fn read_use(value: &Json, at: &str) -> R<Use> {
    let mut o = Obj::open(value, at)?;
    let name = o.text("name")?;
    let path = match o.opt("path") {
        None => Vec::new(),
        Some(Json::Arr(items)) if !items.is_empty() => path_segments(items, &o.place("path"))?,
        Some(_) => return form(&o.place("path"), "expected a non-empty array, or no member"),
    };
    // The uses inside the value of a template name no field (10.8): the member is then absent.
    let fields_at = o.place("fields");
    let fields = match o.opt("fields") {
        None => Vec::new(),
        Some(Json::Arr(items)) if !items.is_empty() => texts(items, &fields_at)?,
        Some(_) => return form(&fields_at, "expected a non-empty array, or no member"),
    };
    sorted_unique(&fields, &fields_at)?;
    let open = o.opt_flag("open")?;
    let guarded = o.opt_flag("guarded")?;
    let host = match o.opt("host") {
        None => None,
        Some(v) => Some(text_of(&v, &o.place("host"))?),
    };
    o.done()?;
    Ok(Use { name, path, fields, open, guarded, host })
}

fn read_uses(items: Vec<Json>, at: &str) -> R<Vec<Use>> {
    items.iter().enumerate().map(|(i, v)| read_use(v, &format!("{at}[{i}]"))).collect()
}

fn read_unknown(value: &Json, at: &str, bounds: &OutlineBounds) -> R<Unknown> {
    let mut o = Obj::open(value, at)?;
    let reason_text = o.text("reason")?;
    let reason = named(&reason_text, &o.place("reason"), "a reason of 10.7", UnknownReason::from_name)?;
    let class = match o.opt("class") {
        None => None,
        Some(v) => Some(text_of(&v, &o.place("class"))?),
    };
    let file = match o.opt("file") {
        None => None,
        Some(v) => {
            let text = text_of(&v, &o.place("file"))?;
            path_of(&text, &o.place("file"), bounds)?;
            Some(text)
        }
    };
    let line = match o.opt("line") {
        None => None,
        Some(v) => Some(number_of(&v, &o.place("line"))?),
    };
    let plugin = match o.opt("plugin") {
        None => None,
        Some(v) => Some(text_of(&v, &o.place("plugin"))?),
    };
    o.done()?;
    if class.is_some() && reason != UnknownReason::LoadError {
        return form(&format!("{at}.class"), "only the reason load_error has a class");
    }
    if plugin.is_some() && reason != UnknownReason::Lookup {
        return form(&format!("{at}.plugin"), "only the reason lookup has a plugin");
    }
    Ok(Unknown { reason, class, file, line, plugin })
}

fn read_unknowns(items: Vec<Json>, at: &str, bounds: &OutlineBounds) -> R<Vec<Unknown>> {
    items.iter().enumerate().map(|(i, v)| read_unknown(v, &format!("{at}[{i}]"), bounds)).collect()
}

fn read_numbers(items: Vec<Json>, at: &str) -> R<Vec<u32>> {
    items.iter().enumerate().map(|(i, v)| number_of(v, &format!("{at}[{i}]"))).collect()
}

fn read_step(value: &Json, at: &str, bounds: &OutlineBounds) -> R<Step> {
    let mut o = Obj::open(value, at)?;
    let key_text = o.text("key")?;
    let key = match StepKey::parse(&key_text) {
        Some(k) => k,
        None => return form(&o.place("key"), "expected 64 lower-case hexadecimal characters"),
    };
    let name = o.text("name")?;
    let action = o.text("action")?;
    let file = o.text("file")?;
    path_of(&file, &o.place("file"), bounds)?;
    let line = o.number("line")?;
    let role = match o.opt("role") {
        None => None,
        Some(v) => Some(text_of(&v, &o.place("role"))?),
    };
    let flags_at = o.place("flags");
    let flag_names = texts(o.array("flags")?, &flags_at)?;
    sorted_unique(&flag_names, &flags_at)?;
    let flags =
        flag_names.iter().map(|n| named(n, &flags_at, "a flag of 10.8", StepFlag::from_name)).collect::<R<Vec<_>>>()?;
    let sets_at = o.place("sets");
    let sets = read_numbers(o.array("sets")?, &sets_at)?;
    let uses_at = o.place("uses");
    let uses = o.array("uses")?;
    if uses.len() > bounds.max_uses_per_step as usize {
        return Err(OutlineError::Limit(Limit::MaxUsesPerStep));
    }
    let uses = read_uses(uses, &uses_at)?;
    let defines = match o.opt("defines") {
        None => Vec::new(),
        Some(Json::Arr(items)) if !items.is_empty() => {
            let at = o.place("defines");
            items.iter().enumerate().map(|(i, v)| read_define(v, &format!("{at}[{i}]"))).collect::<R<Vec<_>>>()?
        }
        Some(_) => return form(&o.place("defines"), "expected a non-empty array, or no member"),
    };
    let include = match o.opt("include") {
        None => None,
        Some(v) => {
            let at = o.place("include");
            let mut i = Obj::open(&v, &at)?;
            let kind = i.text("kind")?;
            let target = i.text("target")?;
            i.done()?;
            Some(Include { kind, target })
        }
    };
    let unknown_at = o.place("unknown");
    let unknown = read_unknowns(o.array("unknown")?, &unknown_at, bounds)?;
    o.done()?;
    Ok(Step { key, name, action, file, line, role, flags, sets, uses: Some(uses), defines, include, unknown })
}

fn read_define(value: &Json, at: &str) -> R<Define> {
    let mut o = Obj::open(value, at)?;
    let how_text = o.text("how")?;
    let how = named(&how_text, &o.place("how"), "a way of 10.8", DefineHow::from_name)?;
    let name = o.text("name")?;
    o.done()?;
    Ok(Define { how, name })
}

fn read_steps(items: Vec<Json>, at: &str, bounds: &OutlineBounds, count: &mut usize) -> R<Vec<Step>> {
    let mut out = Vec::with_capacity(items.len());
    for (i, v) in items.iter().enumerate() {
        *count += 1;
        if *count > bounds.max_steps as usize {
            return Err(OutlineError::Limit(Limit::MaxSteps));
        }
        out.push(read_step(v, &format!("{at}[{i}]"), bounds)?);
    }
    Ok(out)
}

fn read_play(value: &Json, at: &str, bounds: &OutlineBounds, count: &mut usize) -> R<Play> {
    let mut o = Obj::open(value, at)?;
    let play = o.number("play")?;
    let name = o.text("name")?;
    let hosts = o.text("hosts")?;
    let facts_text = o.text("facts")?;
    let facts = named(&facts_text, &o.place("facts"), "a value of facts", FactsMode::from_name)?;
    let sets_at = o.place("sets");
    let sets = read_numbers(o.array("sets")?, &sets_at)?;
    let steps_at = o.place("steps");
    let steps = read_steps(o.array("steps")?, &steps_at, bounds, count)?;
    let handlers_at = o.place("handlers");
    let handlers = read_steps(o.array("handlers")?, &handlers_at, bounds, count)?;
    let unknown_at = o.place("unknown");
    let unknown = read_unknowns(o.array("unknown")?, &unknown_at, bounds)?;
    let controller = o.flag("controller")?;
    let check_mode_off = o.flag("check_mode_off")?;
    o.done()?;
    Ok(Play { play, name, hosts, facts, sets, steps, handlers, unknown, controller, check_mode_off })
}

fn read_value(value: &Json, at: &str, bounds: &OutlineBounds) -> R<SetValue> {
    let mut o = Obj::open(value, at)?;
    let kind_text = o.text("kind")?;
    let kind = named(&kind_text, &o.place("kind"), "a kind of 10.8", ValueKind::from_name)?;
    let text = match o.opt("text") {
        None => None,
        Some(v) => Some(text_of(&v, &o.place("text"))?),
    };
    let uses = match o.opt("uses") {
        None => Vec::new(),
        Some(Json::Arr(items)) if !items.is_empty() => {
            if items.len() > bounds.max_uses_per_step as usize {
                return Err(OutlineError::Limit(Limit::MaxUsesPerStep));
            }
            read_uses(items, &o.place("uses"))?
        }
        Some(_) => return form(&o.place("uses"), "expected a non-empty array, or no member"),
    };
    let paths = match o.opt("paths") {
        None => Vec::new(),
        Some(Json::Arr(items)) if !items.is_empty() => {
            let at = o.place("paths");
            let mut paths = Vec::with_capacity(items.len());
            for (i, item) in items.into_iter().enumerate() {
                let here = format!("{at}[{i}]");
                match item {
                    Json::Arr(segments) if !segments.is_empty() && segments.len() <= MAX_VALUE_PATH_DEPTH => {
                        paths.push(path_segments(segments, &here)?);
                    }
                    _ => return form(&here, format!("expected an array of 1 to {MAX_VALUE_PATH_DEPTH} items")),
                }
            }
            paths
        }
        Some(_) => return form(&o.place("paths"), "expected a non-empty array, or no member"),
    };
    o.done()?;
    let object_like = matches!(kind, ValueKind::Object | ValueKind::List);
    if !paths.is_empty() && !object_like {
        return form(&format!("{at}.paths"), "only an object or a list has paths");
    }
    if !uses.is_empty() && kind != ValueKind::Template {
        return form(&format!("{at}.uses"), "only a template has uses");
    }
    if kind == ValueKind::Encrypted && text.is_some() {
        return form(&format!("{at}.text"), "a value of kind encrypted has no text");
    }
    Ok(SetValue { kind, text, uses, paths })
}

fn read_set(value: &Json, at: &str, bounds: &OutlineBounds) -> R<VarSet> {
    let mut o = Obj::open(value, at)?;
    let id = o.number("id")?;
    let source_text = o.text("source")?;
    let source = named(&source_text, &o.place("source"), "a source of 10.8", SetSource::from_name)?;
    let file = o.text("file")?;
    path_of(&file, &o.place("file"), bounds)?;
    let role = match o.opt("role") {
        None => None,
        Some(v) => Some(text_of(&v, &o.place("role"))?),
    };
    let variables_at = o.place("variables");
    let mut variables = Vec::new();
    for (i, item) in o.array("variables")?.iter().enumerate() {
        let here = format!("{variables_at}[{i}]");
        let mut v = Obj::open(item, &here)?;
        let name = v.text("name")?;
        let line = v.number("line")?;
        let value_json = v.req("value")?;
        let value = read_value(&value_json, &v.place("value"), bounds)?;
        v.done()?;
        variables.push(SetVar { name, line, value });
    }
    o.done()?;
    Ok(VarSet { id, source, file, role, variables })
}

fn from_json(value: &Json, bounds: &OutlineBounds) -> R<Outline> {
    let mut o = Obj::open(value, "")?;
    let format = o.req("format")?;
    if format.as_int() != Some(OUTLINE_FORMAT) {
        return form(".format", format!("expected {OUTLINE_FORMAT}"));
    }
    let ansible = o.text("ansible")?;
    let files_json = o.req("files")?;
    let files_object = match &files_json {
        Json::Obj(map) => map,
        other => return form(".files", format!("expected an object, found {}", other.type_name())),
    };
    if files_object.len() > bounds.max_files as usize {
        return Err(OutlineError::Limit(Limit::MaxFiles));
    }
    let mut files = BTreeMap::new();
    for (path, hash) in files_object {
        let at = format!(".files[{path:?}]");
        let rel = path_of(path, &at, bounds)?;
        let hash = text_of(hash, &at)?;
        if parse_hex32(&hash).is_none() {
            return form(&at, "expected 64 lower-case hexadecimal characters");
        }
        files.insert(rel, hash);
    }
    let playbook_text = o.text("playbook")?;
    let playbook = path_of(&playbook_text, ".playbook", bounds)?;
    let mut count = 0usize;
    let mut plays = Vec::new();
    for (i, item) in o.array("plays")?.iter().enumerate() {
        plays.push(read_play(item, &format!(".plays[{i}]"), bounds, &mut count)?);
    }
    let reserved_at = o.place("reserved");
    let reserved = texts(o.array("reserved")?, &reserved_at)?;
    sorted_unique(&reserved, &reserved_at)?;
    let mut sets = Vec::new();
    for (i, item) in o.array("sets")?.iter().enumerate() {
        sets.push(read_set(item, &format!(".sets[{i}]"), bounds)?);
    }
    let status_text = o.text("status")?;
    let status = named(&status_text, ".status", "a status of 10.8", OutlineStatus::from_name)?;
    o.done()?;
    let outline = Outline { ansible, files, playbook, plays, reserved, sets, status };
    check_form(&outline)?;
    Ok(outline)
}

/// The rules between the members of an outline that the closed forms do not say (10.8): the numbers
/// of the plays, the ids of the sets, the references to them, the keys, and the status.
fn check_form(outline: &Outline) -> R<()> {
    for (i, play) in outline.plays.iter().enumerate() {
        if usize::try_from(play.play).ok() != Some(i + 1) {
            return form(&format!(".plays[{i}].play"), format!("expected {}", i + 1));
        }
    }
    let mut ids = BTreeSet::new();
    for (i, set) in outline.sets.iter().enumerate() {
        if usize::try_from(set.id).ok() != Some(i + 1) {
            return form(&format!(".sets[{i}].id"), format!("expected {}", i + 1));
        }
        ids.insert(set.id);
    }
    let mut keys = BTreeSet::new();
    let mut any_unknown = false;
    for (p, play) in outline.plays.iter().enumerate() {
        if let Some(id) = play.sets.iter().find(|id| !ids.contains(id)) {
            return form(&format!(".plays[{p}].sets"), format!("the set {id} does not exist"));
        }
        any_unknown |= !play.unknown.is_empty();
        for (kind, list) in [("steps", &play.steps), ("handlers", &play.handlers)] {
            for (s, step) in list.iter().enumerate() {
                let at = format!(".plays[{p}].{kind}[{s}]");
                if let Some(id) = step.sets.iter().find(|id| !ids.contains(id)) {
                    return form(&format!("{at}.sets"), format!("the set {id} does not exist"));
                }
                if !keys.insert(step.key.clone()) {
                    return form(&format!("{at}.key"), "two steps have this key (10.9)");
                }
                if (kind == "handlers") != step.flags.contains(&StepFlag::Handler) {
                    return form(&format!("{at}.flags"), "a handler has the flag handler, and no step has it (10.8)");
                }
                any_unknown |= !step.unknown.is_empty();
            }
        }
    }
    let status = if any_unknown { OutlineStatus::Partial } else { OutlineStatus::Complete };
    if outline.status != status {
        return form(".status", format!("expected {} for this outline", status.name()));
    }
    Ok(())
}

// ----------------------------------------------------------------------------------------------
// The check against the copy

/// Check the outline against the files of the copy (10.4 steps 3 and 4): the playbook, each file
/// of the member `files`, the file of each step and of each set are files of the copy, and each
/// hash of the member `files` is the SHA-256 of the file of the copy. The server keeps no path and
/// no hash that the copy does not hold.
pub fn check_copy(outline: &Outline, copy: &FileMap) -> R<()> {
    check_copy_with(outline, |path| copy.get(path).map(|entry| entry.etag.to_hex()))
}

/// The same check, with a lookup that gives the SHA-256 of a file of the copy, or `None` when the
/// copy has no file at the path. The runner uses it when the copy holds only a part of the files
/// that it was given.
pub fn check_copy_with(outline: &Outline, hash_of: impl Fn(&RelPath) -> Option<String>) -> R<()> {
    if hash_of(&outline.playbook).is_none() {
        return Err(OutlineError::Copy(format!("outline.playbook: {} is not a file of the copy", outline.playbook)));
    }
    for (path, hash) in &outline.files {
        match hash_of(path) {
            None => return Err(OutlineError::Copy(format!("outline.files: {path} is not a file of the copy"))),
            Some(found) if found != *hash => {
                return Err(OutlineError::Copy(format!(
                    "outline.files: the hash of {path} is not the hash of the copy"
                )));
            }
            Some(_) => {}
        }
    }
    let known = |text: &str| RelPath::parse(text, usize::MAX).ok().is_some_and(|p| hash_of(&p).is_some());
    for (p, play) in outline.plays.iter().enumerate() {
        for step in play.steps.iter().chain(&play.handlers) {
            if !known(&step.file) {
                return Err(OutlineError::Copy(format!(
                    "outline.plays[{p}]: the file {} of a step is not a file of the copy",
                    step.file
                )));
            }
        }
    }
    for (i, set) in outline.sets.iter().enumerate() {
        if !known(&set.file) {
            return Err(OutlineError::Copy(format!(
                "outline.sets[{i}]: the file {} is not a file of the copy",
                set.file
            )));
        }
    }
    Ok(())
}

// ----------------------------------------------------------------------------------------------
// The writer

fn int(n: u32) -> Json {
    Json::Int(i64::from(n))
}

fn strs(items: &[String]) -> Json {
    Json::Arr(items.iter().map(|s| Json::str(s.as_str())).collect())
}

fn segment(seg: &PathSeg) -> Json {
    match seg {
        PathSeg::Name(n) => Json::str(n.as_str()),
        PathSeg::Index(i) => int(*i),
    }
}

fn use_json(u: &Use) -> Json {
    let mut m = vec![("name", Json::str(u.name.as_str()))];
    if !u.fields.is_empty() {
        m.push(("fields", strs(&u.fields)));
    }
    if !u.path.is_empty() {
        m.push(("path", Json::Arr(u.path.iter().map(segment).collect())));
    }
    if u.open {
        m.push(("open", Json::Bool(true)));
    }
    if u.guarded {
        m.push(("guarded", Json::Bool(true)));
    }
    if let Some(host) = &u.host {
        m.push(("host", Json::str(host.as_str())));
    }
    Json::object(m)
}

fn unknown_json(u: &Unknown) -> Json {
    let mut m = vec![("reason", Json::str(u.reason.name()))];
    if let Some(class) = &u.class {
        m.push(("class", Json::str(class.as_str())));
    }
    if let Some(file) = &u.file {
        m.push(("file", Json::str(file.as_str())));
    }
    if let Some(line) = u.line {
        m.push(("line", int(line)));
    }
    if let Some(plugin) = &u.plugin {
        m.push(("plugin", Json::str(plugin.as_str())));
    }
    Json::object(m)
}

fn step_json(s: &Step) -> Json {
    let mut m = vec![
        ("key", Json::str(s.key.as_str())),
        ("name", Json::str(s.name.as_str())),
        ("action", Json::str(s.action.as_str())),
        ("file", Json::str(s.file.as_str())),
        ("line", int(s.line)),
        ("flags", Json::Arr(s.flags.iter().map(|f| Json::str(f.name())).collect())),
        ("sets", Json::Arr(s.sets.iter().map(|n| int(*n)).collect())),
        ("uses", Json::Arr(s.uses.iter().flatten().map(use_json).collect())),
        ("unknown", Json::Arr(s.unknown.iter().map(unknown_json).collect())),
    ];
    if let Some(role) = &s.role {
        m.push(("role", Json::str(role.as_str())));
    }
    if !s.defines.is_empty() {
        let items = s
            .defines
            .iter()
            .map(|d| Json::object([("how", Json::str(d.how.name())), ("name", Json::str(d.name.as_str()))]))
            .collect();
        m.push(("defines", Json::Arr(items)));
    }
    if let Some(include) = &s.include {
        m.push((
            "include",
            Json::object([("kind", Json::str(include.kind.as_str())), ("target", Json::str(include.target.as_str()))]),
        ));
    }
    Json::object(m)
}

fn play_json(p: &Play) -> Json {
    Json::object([
        ("play", int(p.play)),
        ("name", Json::str(p.name.as_str())),
        ("hosts", Json::str(p.hosts.as_str())),
        ("facts", Json::str(p.facts.name())),
        ("sets", Json::Arr(p.sets.iter().map(|n| int(*n)).collect())),
        ("steps", Json::Arr(p.steps.iter().map(step_json).collect())),
        ("handlers", Json::Arr(p.handlers.iter().map(step_json).collect())),
        ("unknown", Json::Arr(p.unknown.iter().map(unknown_json).collect())),
        ("controller", Json::Bool(p.controller)),
        ("check_mode_off", Json::Bool(p.check_mode_off)),
    ])
}

fn value_json(v: &SetValue) -> Json {
    let mut m = vec![("kind", Json::str(v.kind.name()))];
    if let Some(text) = &v.text {
        m.push(("text", Json::str(text.as_str())));
    }
    if !v.uses.is_empty() {
        m.push(("uses", Json::Arr(v.uses.iter().map(use_json).collect())));
    }
    if !v.paths.is_empty() {
        m.push(("paths", Json::Arr(v.paths.iter().map(|p| Json::Arr(p.iter().map(segment).collect())).collect())));
    }
    Json::object(m)
}

fn set_json(s: &VarSet) -> Json {
    let variables = s
        .variables
        .iter()
        .map(|v| {
            Json::object([("name", Json::str(v.name.as_str())), ("line", int(v.line)), ("value", value_json(&v.value))])
        })
        .collect();
    let mut m = vec![
        ("id", int(s.id)),
        ("source", Json::str(s.source.name())),
        ("file", Json::str(s.file.as_str())),
        ("variables", Json::Arr(variables)),
    ];
    if let Some(role) = &s.role {
        m.push(("role", Json::str(role.as_str())));
    }
    Json::object(m)
}

/// The outline as a JSON value, with the members of 10.8.
pub fn outline_json(outline: &Outline) -> Json {
    let files =
        outline.files.iter().map(|(p, h)| (p.as_str().to_string(), Json::str(h.as_str()))).collect::<BTreeMap<_, _>>();
    Json::object([
        ("format", Json::Int(OUTLINE_FORMAT)),
        ("ansible", Json::str(outline.ansible.as_str())),
        ("files", Json::Obj(files)),
        ("playbook", Json::str(outline.playbook.as_str())),
        ("plays", Json::Arr(outline.plays.iter().map(play_json).collect())),
        ("reserved", strs(&outline.reserved)),
        ("sets", Json::Arr(outline.sets.iter().map(set_json).collect())),
        ("status", Json::str(outline.status.name())),
    ])
}

/// The canonical bytes of an outline (2.4): the form that the helper writes and the store keeps.
pub fn outline_bytes(outline: &Outline) -> Vec<u8> {
    json::to_canonical(&outline_json(outline))
}

// ----------------------------------------------------------------------------------------------
// The stored plan of a run (10.20)

/// The reasons of a failed plan, as 10.20 names them. The list is closed.
pub const FAIL_REASONS: [&str; 8] = [
    "spawn_failed",
    "sandbox_failed",
    "timeout",
    "memory",
    "limit",
    "helper_error",
    "invalid_output",
    "unsupported_ansible",
];

/// The value of the member `status` of a stored plan that failed (10.8, 10.20).
const FAILED_STATUS: &str = "failed";

/// A plan that failed as a whole (10.20), as the store keeps it for a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailedPlan {
    /// The reason: one of [`FAIL_REASONS`].
    pub reason: &'static str,
    /// The bound, for the reason `limit`. It has a value exactly when the reason is `limit`.
    pub limit: Option<Limit>,
}

/// What the store keeps as the plan of a run (2.26, 10.20): an outline, or a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredPlan {
    /// The outline of 10.8.
    Outline(Box<Outline>),
    /// A failed plan.
    Failed(FailedPlan),
}

/// The canonical bytes of the stored form of a failed plan (10.20): `{"format":1,"reason":"<reason>",
/// "status":"failed"}`, with the member `limit` for the reason `limit`.
pub fn failed_plan_bytes(reason: &str, limit: Option<&str>) -> Vec<u8> {
    let mut members = vec![
        ("format", Json::Int(OUTLINE_FORMAT)),
        ("reason", Json::str(reason)),
        ("status", Json::str(FAILED_STATUS)),
    ];
    if let Some(limit) = limit {
        members.push(("limit", Json::str(limit)));
    }
    json::to_canonical(&Json::object(members))
}

/// Read the stored plan of a run. A plan with the status `failed` has the closed members `format`, `reason`,
/// `status` and `limit` (only for the reason `limit`). Any other plan is an outline, read by
/// [`parse_outline`] with the same bounds.
pub fn parse_stored_plan(bytes: &[u8], bounds: &OutlineBounds) -> R<StoredPlan> {
    if u64::try_from(bytes.len()).map_or(true, |n| n > bounds.max_bytes) {
        return Err(OutlineError::Limit(Limit::MaxBytes));
    }
    let max = usize::try_from(bounds.max_bytes).unwrap_or(usize::MAX);
    let value = json::parse(bytes, ReadLimits::bytes(max)).map_err(OutlineError::Json)?;
    let failed = matches!(&value, Json::Obj(map) if map.get("status").and_then(Json::as_str) == Some(FAILED_STATUS));
    if !failed {
        return parse_outline(bytes, bounds).map(|outline| StoredPlan::Outline(Box::new(outline)));
    }
    if let Some(at) = json::canonical_difference(bytes, &value) {
        return Err(OutlineError::NotCanonical(at));
    }
    let mut o = Obj::open(&value, "")?;
    let format = o.req("format")?;
    if format.as_int() != Some(OUTLINE_FORMAT) {
        return form(".format", format!("expected {OUTLINE_FORMAT}"));
    }
    let reason_text = o.text("reason")?;
    let Some(reason) = FAIL_REASONS.iter().copied().find(|r| *r == reason_text) else {
        return form(".reason", format!("expected a reason of 10.20, found {reason_text:?}"));
    };
    o.text("status")?;
    let limit = match o.opt("limit") {
        None => None,
        Some(Json::Str(key)) => match Limit::from_key(&key) {
            Some(limit) => Some(limit),
            None => return form(".limit", format!("expected a key of 10.23, found {key:?}")),
        },
        Some(other) => return form(".limit", format!("expected a text, found {}", other.type_name())),
    };
    if (reason == "limit") != limit.is_some() {
        return form(".limit", "expected a limit exactly for the reason limit");
    }
    o.done()?;
    Ok(StoredPlan::Failed(FailedPlan { reason, limit }))
}
