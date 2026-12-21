# Base skills

The skills of the base residents, the skill of the skipper and the shared contract. `csb skills
sync` assembles the skills that the registry names into `out/skills/`.

| Skill | Content |
|---|---|
| `contract` | Every write that the engine expects, sorted by right of the registry. Its body enters every other assembled skill. |
| `captain`, `unblocker`, `cartographer`, `lookout` | The role of each base resident: what to look at, what to decide, what belongs to the operator. |
| `skipper` | The role of the skipper of an epic. |

## Writing rule

- A skill says what to decide. The contract says how to write it. A skill other than `contract`
  names no `csb` command.
- A skill other than `contract` holds at most 60 lines, with a YAML header (`name`, `description`).
- A base skill sets no cap, threshold, third-party tool or degree of autonomy. The private skill of
  the operator sets them.
- `tests/base_team.rs` checks these rules.

## Registry fields

An entry of `residents.json` (or `local/residents.json`) names its skill and its routine:

| Field | Default | Role |
|---|---|---|
| `id` | required | Id in the database and in the CLI, and name shown by the page. No field `name`. |
| `icon` | required | Icon shown by the page. |
| `skill` | the `id` | Folder of its skill: `skills/<skill>/`, in `local/` first. |
| `routine` | the `id` | Its routine: `out/routines/<routine>.md`, lock `pass:<routine>`. |

## Routines

Every resident gets `out/routines/<routine>.md`: the template `prompts/routine.md` rendered with
`{agent}` (the id), `{routine}` and `{skill}`. The routine locks the pass, reads the answers of the
operator, runs the skill, reports, writes one line in the activity feed and unlocks. A file
`routines/<routine>.md`, at the root or in `local/`, replaces the generated routine.

## Replace a skill

Write `local/skills/<id>/SKILL.md`, or name another folder with `"skill"` in
`local/residents.json`. The assembled skill still carries the contract: a replaced skill loses no
write of the engine.
