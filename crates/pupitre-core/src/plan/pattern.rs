// SPDX-License-Identifier: MIT OR Apache-2.0
//! The host patterns of a play (10.10): the rules of `InventoryManager` of ansible-core.
//!
//! The functions follow `split_host_pattern`, `order_patterns`, `_evaluate_patterns`,
//! `_match_one_pattern`, `_split_subscript`, `_apply_subscript` and `_enumerate_matches` of
//! `ansible/inventory/manager.py` (ansible-core 2.19 to 2.21). A test compares the result with
//! `ansible-playbook --list-hosts` (10.25).
//!
//! The result keeps the order that Ansible gives to the hosts of a play. A group lists the hosts of
//! its child groups first, then its own hosts.

use std::collections::{HashMap, HashSet};

use super::regex::Regex;
use crate::folder::model::InventoryModel;

/// The pattern cannot be read: a regular expression outside the subset of `regex.rs`, or a
/// subscript that no host matches (Ansible raises an error). The plan then says `hosts_pattern`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError(pub String);

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PatternError {}

/// The inventory as the patterns see it: the hosts in the order of the file, and each group with
/// its hosts in the order of `Group.get_hosts()`.
#[derive(Debug, Clone)]
pub struct InvView {
    /// The host names, in the order of the hosts file.
    pub hosts: Vec<String>,
    /// The groups in the order of the file (`all` and `ungrouped` first), with the indexes of
    /// their hosts.
    pub groups: Vec<(String, Vec<usize>)>,
}

impl InvView {
    /// The view of an inventory of the folder model. The group `all` has no own host here: Ansible
    /// gives it the hosts that the file names under `all.hosts` first, and the folder model lists
    /// each host in `all`. Use [`InvView::with_all`] when the hosts file is at hand.
    pub fn of(inventory: &InventoryModel) -> InvView {
        InvView::with_all(inventory, &[])
    }

    /// The view of an inventory, with the hosts that the hosts file names directly under
    /// `all.hosts`, in the order of the file. Ansible lists them first for the pattern `all`.
    pub fn with_all(inventory: &InventoryModel, explicit_all: &[String]) -> InvView {
        let hosts: Vec<String> = inventory.hosts.iter().map(|h| h.name.as_str().to_string()).collect();
        let index: HashMap<&str, usize> = hosts.iter().enumerate().map(|(i, h)| (h.as_str(), i)).collect();
        let by_name: HashMap<&str, usize> =
            inventory.groups.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
        let mut groups = Vec::with_capacity(inventory.groups.len());
        for (g, group) in inventory.groups.iter().enumerate() {
            let own: Vec<usize> = if group.name.as_str() == "all" {
                explicit_all.iter().filter_map(|h| index.get(h.as_str()).copied()).collect()
            } else {
                group.hosts.iter().filter_map(|h| index.get(h.as_str()).copied()).collect()
            };
            groups.push((group.name.as_str().to_string(), group_hosts(inventory, &by_name, &index, g, own)));
        }
        InvView { hosts, groups }
    }
}

/// `Group.get_hosts()` of ansible-core 2.19 to 2.21: the own hosts first, then the hosts of the
/// descendants, level by level, with no repeat. Ansible walks a level with a Python set, so the
/// order inside one level below the first is not fixed. This function walks each level in the
/// order of the lists.
fn group_hosts(
    inventory: &InventoryModel,
    by_name: &HashMap<&str, usize>,
    index: &HashMap<&str, usize>,
    group: usize,
    own: Vec<usize>,
) -> Vec<usize> {
    let mut out = Vec::new();
    let mut seen_hosts = HashSet::new();
    for h in own {
        if seen_hosts.insert(h) {
            out.push(h);
        }
    }
    let mut seen_groups: HashSet<usize> = HashSet::from([group]);
    let mut level: Vec<usize> = vec![group];
    // The model has no loop (2.2). The seen set bounds the walk.
    while !level.is_empty() {
        let mut next = Vec::new();
        for g in &level {
            for child in &inventory.groups[*g].children {
                let Some(c) = by_name.get(child.as_str()).copied() else { continue };
                if seen_groups.insert(c) {
                    next.push(c);
                    for host in &inventory.groups[c].hosts {
                        if let Some(h) = index.get(host.as_str())
                            && seen_hosts.insert(*h)
                        {
                            out.push(*h);
                        }
                    }
                }
            }
        }
        level = next;
    }
    out
}

/// Split a pattern text in single patterns, as `split_host_pattern` does.
pub fn split(text: &str) -> Vec<String> {
    let pieces: Vec<String> = if text.contains(',') {
        text.split(',').map(str::to_string).collect()
    } else if is_single_address(text) {
        vec![text.to_string()]
    } else {
        findall(text)
    };
    pieces.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// True when `parse_address(text, allow_ranges=True)` of Ansible accepts the text. The text is a
/// name with an optional `:port`. The name is a host name with ranges (`web[1:3]`), or an IPv4
/// or an IPv6 address. Another text is a list of patterns that `findall` splits.
fn is_single_address(text: &str) -> bool {
    let mut name = text;
    if let Some((head, port)) = text.rsplit_once(':') {
        let bracket_free = !head.contains(':') || head.contains('[');
        if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && bracket_free && depth_zero_colons(head) == 0
        {
            name = head;
        }
    }
    is_hostname(name) || is_ipv6(name)
}

/// The count of colons of a text that no bracket holds.
fn depth_zero_colons(text: &str) -> usize {
    let mut depth = 0u32;
    let mut count = 0;
    for c in text.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => count += 1,
            _ => {}
        }
    }
    count
}

/// A range of a label: `[a:z]`, `[0:9]`, with an optional `:step`.
fn is_range(text: &str) -> bool {
    let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) else { return false };
    let parts: Vec<&str> = inner.split(':').collect();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let letter = |s: &str| s.len() == 1 && s.bytes().all(|b| b.is_ascii_alphabetic());
    match parts.as_slice() {
        [a, b] => (digits(a) && digits(b)) || (letter(a) && letter(b)),
        [a, b, step] => digits(step) && ((digits(a) && digits(b)) || (letter(a) && letter(b))),
        _ => false,
    }
}

fn is_label(label: &str) -> bool {
    let chars: Vec<char> = label.chars().collect();
    let mut i = 0;
    let mut last_plain = true;
    let mut any = false;
    while i < chars.len() {
        if chars[i] == '[' {
            let Some(close) = chars[i..].iter().position(|c| *c == ']') else { return false };
            let piece: String = chars[i..=i + close].iter().collect();
            if !is_range(&piece) {
                return false;
            }
            i += close + 1;
            last_plain = true;
        } else {
            let c = chars[i];
            let word = c.is_alphanumeric() || c == '_';
            if !(word || (any && c == '-')) {
                return false;
            }
            last_plain = c != '_' && c != '-';
            i += 1;
        }
        any = true;
    }
    any && last_plain
}

/// The `hostname` pattern of Ansible: labels with dots.
fn is_hostname(text: &str) -> bool {
    !text.is_empty() && text.split('.').all(is_label)
}

/// A loose check of the `ipv6` pattern: hexadecimal groups with at least `::` or seven colons.
fn is_ipv6(text: &str) -> bool {
    text.contains(':')
        && text.bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        && (text.contains("::") || text.matches(':').count() == 7)
}

/// `re.findall` of the pattern `(?:[^\s:\[\]]|\[[^\]]*\])+`.
fn findall(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        loop {
            match chars.get(j) {
                Some(c) if !c.is_whitespace() && !matches!(c, ':' | '[' | ']') => j += 1,
                Some('[') => match chars[j..].iter().position(|c| *c == ']') {
                    Some(close) => j += close + 1,
                    None => break,
                },
                _ => break,
            }
        }
        if j > i {
            out.push(chars[i..j].iter().collect());
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// The hosts that one single pattern text matches, in the order that Ansible gives.
fn match_one(view: &InvView, pattern: &str) -> Result<Vec<usize>, PatternError> {
    let pattern = pattern.strip_prefix(['&', '!']).unwrap_or(pattern);
    let (expr, subscript) = split_subscript(pattern);
    let hosts = enumerate(view, expr)?;
    apply_subscript(hosts, subscript)
        .ok_or_else(|| PatternError(format!("no host matched the subscripted pattern {pattern:?}")))
}

type Subscript = Option<(i64, Option<i64>)>;

/// `PATTERN_WITH_SUBSCRIPT`: `^(.+)\[(?:(-?[0-9]+)|([0-9]+)([:-])([0-9]*))\]$`.
fn split_subscript(pattern: &str) -> (&str, Subscript) {
    if pattern.starts_with('~') || !pattern.ends_with(']') {
        return (pattern, None);
    }
    let Some(open) = pattern.rfind('[') else { return (pattern, None) };
    if open == 0 {
        return (pattern, None);
    }
    let body = &pattern[open + 1..pattern.len() - 1];
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let single = body.strip_prefix('-').unwrap_or(body);
    if digits(single) {
        return match body.parse::<i64>() {
            Ok(n) => (&pattern[..open], Some((n, None))),
            Err(_) => (pattern, None),
        };
    }
    for sep in [':', '-'] {
        if let Some((start, end)) = body.split_once(sep)
            && digits(start)
            && (end.is_empty() || digits(end))
        {
            let end = if end.is_empty() { Ok(-1) } else { end.parse::<i64>() };
            let (Ok(start), Ok(end)) = (start.parse::<i64>(), end) else { return (pattern, None) };
            return (&pattern[..open], Some((start, Some(end))));
        }
    }
    (pattern, None)
}

/// `_apply_subscript`. `None` is the `IndexError` of Ansible.
fn apply_subscript(hosts: Vec<usize>, subscript: Subscript) -> Option<Vec<usize>> {
    let Some((start, end)) = subscript else { return Some(hosts) };
    if hosts.is_empty() {
        return Some(hosts);
    }
    let len = hosts.len() as i64;
    match end {
        // The Python test `if end:` is false for `None` and for `0`, so `[2:0]` is the index 2.
        None | Some(0) => {
            let at = if start < 0 { start + len } else { start };
            usize::try_from(at).ok().and_then(|i| hosts.get(i)).map(|h| vec![*h])
        }
        Some(end) => {
            let end = if end == -1 { len - 1 } else { end };
            let from = start.clamp(0, len) as usize;
            let to = (end + 1).clamp(0, len) as usize;
            Some(if from < to { hosts[from..to].to_vec() } else { Vec::new() })
        }
    }
}

enum Matcher {
    Glob(Regex),
    Regex(Regex),
}

impl Matcher {
    fn compile(pattern: &str) -> Result<Matcher, PatternError> {
        let bad = |e: super::regex::RegexError| PatternError(format!("invalid host list pattern: {}", e.0));
        match pattern.strip_prefix('~') {
            Some(source) => Regex::compile(source).map(Matcher::Regex).map_err(bad),
            None => Regex::glob(pattern).map(Matcher::Glob).map_err(bad),
        }
    }

    fn is_match(&self, text: &str) -> bool {
        match self {
            Matcher::Glob(r) | Matcher::Regex(r) => r.is_match(text),
        }
    }
}

/// `_enumerate_matches`.
fn enumerate(view: &InvView, pattern: &str) -> Result<Vec<usize>, PatternError> {
    let matcher = Matcher::compile(pattern)?;
    let mut results = Vec::new();
    let mut any_group = false;
    for (name, hosts) in &view.groups {
        if matcher.is_match(name) {
            any_group = true;
            results.extend(hosts.iter().copied());
        }
    }
    if !any_group || pattern.starts_with('~') || pattern.contains(['.', '?', '*', '[']) {
        for (i, host) in view.hosts.iter().enumerate() {
            if matcher.is_match(host) {
                results.push(i);
            }
        }
    }
    Ok(results)
}

/// The hosts that a pattern text targets, in the order of the play. An error means that the
/// pattern is unreadable.
pub fn evaluate(view: &InvView, text: &str) -> Result<Vec<usize>, PatternError> {
    let patterns = split(text);
    if patterns.is_empty() {
        return Err(PatternError("the pattern is empty".to_string()));
    }
    let mut ordered: Vec<&str> = patterns.iter().filter(|p| !p.starts_with(['!', '&'])).map(String::as_str).collect();
    if ordered.is_empty() {
        ordered.push("all");
    }
    ordered.extend(patterns.iter().filter(|p| p.starts_with('&')).map(String::as_str));
    ordered.extend(patterns.iter().filter(|p| p.starts_with('!')).map(String::as_str));
    let mut hosts: Vec<usize> = Vec::new();
    for p in ordered {
        if let Some(i) = view.hosts.iter().position(|h| h == p) {
            hosts.push(i);
            continue;
        }
        let that = match_one(view, p)?;
        match p.as_bytes()[0] {
            b'!' => {
                let that: HashSet<usize> = that.into_iter().collect();
                hosts.retain(|h| !that.contains(h));
            }
            b'&' => {
                let that: HashSet<usize> = that.into_iter().collect();
                hosts.retain(|h| that.contains(h));
            }
            _ => {
                let existing: HashSet<usize> = hosts.iter().copied().collect();
                hosts.extend(that.into_iter().filter(|h| !existing.contains(h)));
            }
        }
    }
    let mut seen = HashSet::new();
    hosts.retain(|h| seen.insert(*h));
    Ok(hosts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> InvView {
        // all: ungrouped(db-09) web(web-01 web-02 web-03) canary(web-02) ; all.hosts also holds each host
        InvView {
            hosts: ["web-01", "web-02", "web-03", "db-01", "db-02", "app.example"].map(str::to_string).to_vec(),
            groups: vec![
                ("all".into(), vec![0, 1, 2, 3, 4, 5]),
                ("ungrouped".into(), vec![5]),
                ("web".into(), vec![0, 1, 2]),
                ("db".into(), vec![3, 4]),
                ("canary".into(), vec![1]),
            ],
        }
    }

    fn names(v: &InvView, text: &str) -> Vec<String> {
        evaluate(v, text).unwrap().into_iter().map(|i| v.hosts[i].clone()).collect()
    }

    #[test]
    fn p10_10_the_split_follows_split_host_pattern() {
        assert_eq!(split("a,b[1], c[2:3] , d"), ["a", "b[1]", "c[2:3]", "d"]);
        assert_eq!(split("web:db"), ["web", "db"]);
        assert_eq!(split("web:!db"), ["web", "!db"]);
        assert_eq!(split("web[0:2]"), ["web[0:2]"]);
        assert_eq!(split("web[0:2]:db"), ["web[0:2]", "db"]);
        assert_eq!(split("web:&canary"), ["web", "&canary"]);
        assert_eq!(split("a b"), ["a", "b"]);
        assert_eq!(split("a b,c d"), ["a b", "c d"]);
        assert_eq!(split("web:22"), ["web:22"]);
        assert_eq!(split("web*:22"), ["web*", "22"]);
        assert_eq!(split("web-01*"), ["web-01*"]);
        assert_eq!(split("~web-0[12]"), ["~web-0[12]"]);
    }

    #[test]
    fn p10_10_each_pattern_form_gives_the_hosts_of_ansible() {
        let v = view();
        assert_eq!(names(&v, "web"), ["web-01", "web-02", "web-03"]);
        assert_eq!(names(&v, "all"), ["web-01", "web-02", "web-03", "db-01", "db-02", "app.example"]);
        assert_eq!(names(&v, "*"), names(&v, "all"));
        assert_eq!(names(&v, "web-0*"), ["web-01", "web-02", "web-03"]);
        assert_eq!(names(&v, "web:db"), ["web-01", "web-02", "web-03", "db-01", "db-02"]);
        assert_eq!(names(&v, "web,db"), names(&v, "web:db"));
        assert_eq!(names(&v, "web:&canary"), ["web-02"]);
        assert_eq!(names(&v, "web:!canary"), ["web-01", "web-03"]);
        assert_eq!(names(&v, "!canary"), ["web-01", "web-03", "db-01", "db-02", "app.example"]);
        assert_eq!(names(&v, "web[0]"), ["web-01"]);
        assert_eq!(names(&v, "web[-1]"), ["web-03"]);
        assert_eq!(names(&v, "web[0:1]"), ["web-01", "web-02"]);
        assert_eq!(names(&v, "web[1:]"), ["web-02", "web-03"]);
        assert_eq!(names(&v, "~web-0[12]"), ["web-01", "web-02"]);
        assert_eq!(names(&v, "~(web|db)-01"), ["web-01", "db-01"]);
        assert_eq!(names(&v, "app.example"), ["app.example"]);
        assert_eq!(names(&v, "nothing"), Vec::<String>::new());
    }

    #[test]
    fn p10_10_a_subscript_with_no_host_or_a_bad_expression_is_unreadable() {
        let v = view();
        assert!(evaluate(&v, "web[9]").is_err());
        assert!(evaluate(&v, "~(?=a)").is_err());
        assert!(evaluate(&v, "").is_err());
        // A subscript on an empty result is no error.
        assert_eq!(names(&v, "nothing[3]"), Vec::<String>::new());
    }

    #[test]
    fn p10_10_the_range_end_zero_is_the_index_as_in_ansible() {
        let v = view();
        assert_eq!(names(&v, "web[1:0]"), ["web-02"]);
    }
}
