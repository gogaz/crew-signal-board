use crate::agents;
use crate::config::{Config, Paths};
use crate::harness::LoginCheck;
use crate::login;
use crate::{db, Result, EXIT_LOCKED};
use rusqlite::Connection;

pub const AGENT: &str = "admiral";
pub const EPIC_MAX: usize = 5;
/// Reason of the line of a manual epic: the engine launches neither its skipper nor its pawns.
const MANUAL: &str = "manual epic";

pub struct Tour {
    pub lines: Vec<String>,
    pub summary: String,
    pub failed: bool,
}

fn label(e: &db::Task) -> String {
    if e.emoji.is_empty() {
        format!("epic {}", e.id)
    } else {
        e.emoji.clone()
    }
}

/// Admiral round: one skipper per open epic that is not manual (lock `<epic id>`), then the pawns
/// of `pawns`, and the summary published in the feed.
pub fn tour(paths: &Paths, cfg: &Config, conn: &mut Connection) -> Result<Tour> {
    if let Some(LoginCheck::Failed(why)) = login::refresh(paths, conn, AGENT)? {
        let summary = format!("Round held: login check failed: {why}");
        db::publish_pass(conn, AGENT, &summary, None, Some(db::PassOutcome::Failed))?;
        return Ok(Tour {
            lines: vec![format!("login check failed: {why}: no launch")],
            summary,
            failed: true,
        });
    }
    let epics = db::epics(conn, false)?;
    let mut lines = Vec::new();
    let mut blocked = Vec::new();
    let mut failed = false;
    let mut skippers = 0;
    for e in &epics {
        if e.is_manual() {
            lines.push(format!("{}\t{}\tskipper: nothing: {MANUAL}", e.id, e.emoji));
            continue;
        }
        let reason = "admiral round";
        let line = match agents::launch_skipper(paths, cfg, conn, e.id, reason, None, AGENT) {
            Ok(out) => {
                skippers += 1;
                format!("skipper launched {}", out.session_id.unwrap_or_default())
            }
            Err(err) if err.code == EXIT_LOCKED => format!("skipper: nothing: {err}"),
            Err(err) => {
                failed = true;
                blocked.push(format!("{} skipper failed", label(e)));
                format!("skipper: failed: {err}")
            }
        };
        lines.push(format!("{}\t{}\t{line}", e.id, e.emoji));
    }
    let p = pawns_of(paths, cfg, conn, &epics, false)?;
    lines.extend(p.lines);
    blocked.extend(p.blocked);
    failed |= p.failed;
    let rest = if blocked.is_empty() {
        "nothing blocked".to_string()
    } else {
        format!("blocked: {}", blocked.join("; "))
    };
    let summary = format!(
        "Round: skippers launched: {skippers}, pawns launched: {}, {rest}.",
        p.launched
    );
    let outcome = if failed {
        db::PassOutcome::Failed
    } else if skippers == 0 && p.launched == 0 && blocked.is_empty() {
        db::PassOutcome::Quiet
    } else {
        db::PassOutcome::Work
    };
    db::publish_pass(conn, AGENT, &summary, None, Some(outcome))?;
    Ok(Tour {
        lines,
        summary,
        failed,
    })
}

/// The pawn step of a round: lines, refusals, number of pawns launched.
pub struct Pawns {
    pub lines: Vec<String>,
    pub blocked: Vec<String>,
    pub launched: i64,
    pub failed: bool,
}

/// The pawn of each `ready` subtask of an open automatic epic with an approved plan, with the
/// rules of the admiral round, and the subtask set `in-progress`. The number of open PRs of the
/// operator stops no pawn of an epic: its PRs fill the PR slots, and the arbiter waits. Used by the round and by the tick, which
/// publishes no pass. `dry`: prints what it would launch, launches nothing.
pub fn pawns(paths: &Paths, cfg: &Config, conn: &mut Connection, dry: bool) -> Result<Tour> {
    let epics = db::epics(conn, false)?;
    let p = pawns_of(paths, cfg, conn, &epics, dry)?;
    Ok(Tour {
        lines: p.lines,
        summary: String::new(),
        failed: p.failed,
    })
}

fn pawns_of(
    paths: &Paths,
    cfg: &Config,
    conn: &mut Connection,
    epics: &[db::Task],
    dry: bool,
) -> Result<Pawns> {
    let mut lines = Vec::new();
    let mut blocked = Vec::new();
    let mut failed = false;
    let open_questions = db::questions(conn, &["open".to_string()], None)?;
    let mut pawns = 0;
    for e in epics {
        if e.is_manual() {
            lines.push(format!("{}\t{}\tpawns: nothing: {MANUAL}", e.id, e.emoji));
            continue;
        }
        let kids = db::list(conn, &[], false, None, db::Scope::Children(e.id))?;
        let mut ready: Vec<&db::Task> = kids.iter().filter(|k| k.state == "ready").collect();
        ready.sort_by_key(|k| k.id);
        if ready.is_empty() {
            continue;
        }
        if !e.plan_validated() {
            blocked.push(format!("{} plan to approve", label(e)));
            for k in ready {
                lines.push(format!(
                    "{}\t{}\tpawn: nothing: plan to approve",
                    k.id, e.emoji
                ));
            }
            continue;
        }
        let mut active = kids
            .iter()
            .filter(|k| k.state == "in-progress" || k.state == "in-review")
            .count();
        for k in ready {
            let question = open_questions
                .iter()
                .find(|q| q.task_id == Some(k.id) || (k.pr_url.is_some() && q.ref_url == k.pr_url));
            let refusal = if let Some(q) = question {
                Some(format!("open question {}", q.id))
            } else if active >= EPIC_MAX {
                Some(format!("{EPIC_MAX} open PRs or running pawns in the epic"))
            } else {
                None
            };
            if let Some(why) = refusal {
                blocked.push(format!("{} #{} {why}", label(e), k.id));
                lines.push(format!("{}\t{}\tpawn: nothing: {why}", k.id, e.emoji));
                continue;
            }
            let mode = cfg.admiral_pawn_mode.as_str();
            if dry {
                lines.push(format!("{}\t{}\twould launch pawn {mode}", k.id, e.emoji));
                active += 1;
                pawns += 1;
                continue;
            }
            let line = match agents::launch(paths, cfg, conn, k.id, mode, AGENT) {
                Ok(out) => {
                    let mut f = db::Fields::default();
                    f.set("state", "in-progress");
                    let note = format!("Pawn launched by the admiral, mode {mode}.");
                    db::engine_update(conn, &k.id.to_string(), f, AGENT, Some(&note))?;
                    active += 1;
                    pawns += 1;
                    format!(
                        "pawn launched {mode} {}",
                        out.session_id.unwrap_or_default()
                    )
                }
                Err(err) if err.code == EXIT_LOCKED => format!("pawn: nothing: {err}"),
                Err(err) => {
                    failed = true;
                    blocked.push(format!("{} #{} pawn failed", label(e), k.id));
                    format!("pawn: failed: {err}")
                }
            };
            lines.push(format!("{}\t{}\t{line}", k.id, e.emoji));
        }
    }
    Ok(Pawns {
        lines,
        blocked,
        launched: pawns,
        failed,
    })
}
