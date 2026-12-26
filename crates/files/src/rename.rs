//! Batch rename: plan, show, apply, undo.

use crate::fsx::{lstat, name_of};
use crate::moves::{self, Move, by_depth};
use crate::rules::{Rule, Rules, Subject, problem, split};
use crate::walk::{roots, text};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use xnz_core::names::path_key;
use xnz_core::{CallCtx, Error, ErrorCode, Result};

const MAX_ITEMS: usize = 100_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    paths: Vec<PathBuf>,
    rules: Vec<Rule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Unchanged,
    Conflict,
    Invalid,
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub path: PathBuf,
    pub new_name: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

impl Item {
    fn target(&self) -> PathBuf {
        self.path.with_file_name(&self.new_name)
    }
    fn flag(&mut self, status: Status, reason: &'static str) {
        (self.status, self.reason) = (status, Some(reason));
    }
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub items: Vec<Item>,
    pub ok: usize,
    pub problems: usize,
}

pub fn plan(paths: &[PathBuf], rules: Vec<Rule>) -> Result<Plan> {
    let rules = Rules::compile(rules)?;
    let paths = roots(paths)?;
    if paths.len() > MAX_ITEMS {
        return Err(Error::new(ErrorCode::TooLarge, format!("more than {MAX_ITEMS} files")));
    }
    let mut per_folder: HashMap<PathBuf, usize> = HashMap::new();
    let mut items: Vec<Item> = Vec::with_capacity(paths.len());
    for (index, path) in paths.into_iter().enumerate() {
        items.push(plan_one(&rules, path, index, &mut per_folder));
    }
    mark_conflicts(&mut items);
    let count = |s: &[Status]| items.iter().filter(|i| s.contains(&i.status)).count();
    let (ok, problems) = (count(&[Status::Ok]), count(&[Status::Conflict, Status::Invalid]));
    Ok(Plan { items, ok, problems })
}

fn plan_one(rules: &Rules, path: PathBuf, index: usize, per_folder: &mut HashMap<PathBuf, usize>) -> Item {
    let mut item = Item { new_name: name_of(&path), path, status: Status::Ok, reason: None };
    let (Some(old), Some(parent)) = (item.path.file_name(), item.path.parent()) else {
        item.flag(Status::Invalid, "not_renamable");
        return item;
    };
    // A name JSON cannot carry back unchanged could not be journaled either.
    let (Some(old), Some(_)) = (old.to_str(), text(&item.path)) else {
        item.flag(Status::Invalid, "unsupported_name");
        return item;
    };
    let meta = match lstat(&item.path) {
        Ok(m) => m,
        Err(e) => {
            item.flag(Status::Invalid, crate::walk::reason_of(&e));
            return item;
        }
    };
    let seen = per_folder.entry(parent.into()).or_default();
    let (stem, ext) = split(old, meta.is_dir());
    let subject = Subject {
        stem,
        ext,
        parent: name_of(parent),
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        index,
        index_in_folder: *seen,
    };
    *seen += 1;
    let new = rules.apply(&subject);
    item.status = if new == old { Status::Unchanged } else { Status::Ok };
    if item.status == Status::Ok
        && let Some(why) = problem(&new)
    {
        item.flag(Status::Invalid, why);
    }
    item.new_name = new;
    item
}

fn mark_conflicts(items: &mut [Item]) {
    let mut wanted: HashMap<String, usize> = HashMap::new();
    for i in items.iter().filter(|i| i.status == Status::Ok) {
        *wanted.entry(path_key(&i.target())).or_default() += 1;
    }
    let sources: HashMap<String, usize> = items.iter().enumerate().map(|(n, i)| (path_key(&i.path), n)).collect();
    for i in items.iter_mut().filter(|i| i.status == Status::Ok) {
        if wanted[&path_key(&i.target())] > 1 {
            i.flag(Status::Conflict, "duplicate");
        }
    }
    // A name held by a selected file is free only if that file really leaves, which may itself
    // turn out to be impossible, so repeat until nothing changes.
    loop {
        let blocked: Vec<usize> = (0..items.len())
            .filter(|&n| items[n].status == Status::Ok)
            .filter(|&n| {
                let target = items[n].target();
                match sources.get(&path_key(&target)) {
                    Some(&other) if other == n => false,
                    Some(&other) if items[other].status == Status::Ok => false,
                    _ => crate::fsx::occupied(&target),
                }
            })
            .collect();
        if blocked.is_empty() {
            break;
        }
        blocked.into_iter().for_each(|n| items[n].flag(Status::Conflict, "exists"));
    }
}

pub fn call_plan(_: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    Ok(serde_json::to_value(plan(&a.paths, a.rules)?)?)
}

pub fn call_apply(ctx: &CallCtx, args: Value) -> Result<Value> {
    let a: Args = serde_json::from_value(args)?;
    let p = plan(&a.paths, a.rules)?;
    if let Some(bad) = p.items.iter().find(|i| matches!(i.status, Status::Conflict | Status::Invalid)) {
        let why = bad.reason.unwrap_or_default();
        return Err(Error::input(format!(
            "{} name(s) cannot be used; first: `{}` -> `{}` ({why})",
            p.problems,
            bad.path.display(),
            bad.new_name
        )));
    }
    let moves: Vec<Move> =
        p.items.iter().filter(|i| i.status == Status::Ok).map(|i| Move::new(i.path.clone(), i.target())).collect();
    let renamed = moves.len();
    let id = moves::apply(ctx.env, "rename", by_depth(moves), vec![], &ctx.cancel)?;
    Ok(json!({ "journal_id": id, "renamed": renamed }))
}
