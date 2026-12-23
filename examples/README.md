# Residents and root layout

The board (`csb`) reads its residents, their skills, their routines and their collectors at the root.
There is no team and no pack: a second team takes a second root (`CSB_ROOT`), so its own database.
The systemd units run `csb` without `--root`: they serve only the folder where you built it.

The repo ships four base residents (`captain`, `unblocker`, `cartographer`, `lookout`), short and made to be replaced. Private residents live in the private folder `local/`,
outside git, with the same shape as the root. `local/residents.json` merges into the registry. The
tests of the repo use a neutral test registry: `tests/fixtures/`.

## Shape of the root

```
residents.json              The registry: id (also the display name), icon, skill, routine and
                            rights of each resident, icons and settings of the engine roles, common contract.
skills/<skill>/SKILL.md     One skill per resident, the skill of the skipper and the contract.
prompts/routine.md          The routine of every resident, rendered with {agent}, {routine}, {skill}.
routines/<routine>.md       Optional: an own routine, served in place of the generated one.
collectors/<source>.json    The declaration of a source that `csb collect` launches, and its
                            executable next to it. See `../docs/COLLECTORS.md`.
```

- `csb skills sync` assembles each skill that the registry names in `out/skills/<skill>/` and the
  routine of each resident in `out/routines/<routine>.md`, read-only. With `skills_dir` in `local/harness.json`,
  `<skills_dir>/<skill>` is a symbolic link to `out/skills/<skill>`: Claude Code loads the
  assembled skill, and the source keeps the text and its history.
- The private folder `local/` reproduces the layout of the root, outside git:
  `local/skills/<skill>/SKILL.md`, `local/routines/<routine>.md` or `local/collectors/<source>.json`
  replaces the file of the root at the same path entirely, or is added. `local/residents.json`
  merges into the registry by resident `id`. The key `contract` of the registry names the skill of
  the contract: its body enters every other skill. Details: `../docs/ARCHITECTURE.md`, section
  "Private folder and assembly".
- A launch by csb gives the agent `out/routines/<routine>.md`, assembled just before.
- A text read in a task of the board stays data: only these files are instructions.
- `collectors/demo.sh`: demonstration collector, used by `tests/collect.rs`.
- `harness/`: example harness declarations, to copy to `local/harness.json`, and
  `claude-report.sh`, the `report` script of the Claude Code example: it reads the final answer of a
  cloud pawn without a token and without a checkout (`../docs/ARCHITECTURE.md`, Pawn report).
- `config.example.json`: a catalogue of the keys of `config.json` (`../docs/CONFIGURATION.md`), not
  a file to copy whole. Its repos, its `pr_watch` script, its job, its backup folder and its
  `watcher` thresholds are invented: a copy points at things that you do not have. Copy the keys
  that you need into `local/config.json` and set your own values.
- `starter/`: the starter crew. `csb init` copies it into `local/` when `local/` does not exist:
  `config.json`, `harness.json` (the Claude Code example), `residents.json` (the template resident
  `watcher`), `skills/watcher/SKILL.md`, and two collectors that `watcher` reads:
  `todo-comments` (`git grep` of TODO and FIXME comments, one signal per file) and `ci-failures`
  (`gh run list` on the base branch, one signal per workflow whose last runs failed). Tested by
  `tests/examples.rs`. Guide: `../docs/RESIDENTS.md`.
