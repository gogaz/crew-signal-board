# Contributing

Thank you for your help. Read `CLAUDE.md` first: it holds the rules that do not move and the
philosophy of the project. A change that goes against them needs a reason.

## Prerequisites

- Linux with a systemd user session, to install and run the board.
- A stable Rust toolchain (`cargo`, `rustfmt`, `clippy`) and a C compiler.
- `git`, `make`, Firefox, and Node.js 22.13 or later (the page test uses `node:sqlite`).

## Check your change

```bash
make check   # fmt, clippy, Rust tests, headless Firefox test
```

It must pass before you open a pull request. GitHub Actions runs the same checks on each pull
request (`.github/workflows/ci.yml`). `docs/TESTS.md` says what each check covers.

- A test never calls a real agent. It uses `tests/fake-claude.sh` and never `systemd-run`.
- Each test works in a temporary folder. It never touches your database.
- A new behavior or a fixed bug gets a test.

## Pull requests

- One small change per pull request.
- Write everything in English: code, comments, messages, docs, specs. Use short sentences.
- Update the docs that your change touches: `README.md`, `docs/`, and the CLI reference
  `.claude/skills/csb/SKILL.md`.
- Put no private data in examples, tests or docs: no real company, person, issue id, host, path or
  secret. Use neutral names such as `acme/app`.

## Behavior specs

`openspec/specs/` gives the expected behavior, one spec per capability
([OpenSpec](https://github.com/Fission-AI/OpenSpec)). A behavior change updates the specs in the
same pull request. git ignores `openspec/changes/`: your proposals stay local drafts.

Each new or changed scenario needs a test. Name the scenario in a comment above the test, with the
exact titles of the spec: `// spec: <capability> / <requirement> / <scenario>`. `cargo test` fails
without it. A proposal holds its tests in its folder `tests/`; move them when the work starts. The
rules are in `docs/TESTS.md`, section "Scenarios and tests".

## Report a security problem

Do not open a public issue. Use the private vulnerability reporting of GitHub: the "Security" tab
of the repository, then "Report a vulnerability". Read first the known limits in
`docs/ARCHITECTURE.md`, section Security.
