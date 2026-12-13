Spawn 64 subagents (one at a time, keep 64 alive), each scoped to exactly one crate under /home/kenneth/LYNX-SHARE/rust/crates (list: lynx-app, lynx-bridge, lynx-bridge-b, lynx-codecs, lynx-codecs-b, lynx-codecs-c, lynx-core, lynx-core-d, lynx-core-e, lynx-core-f, lynx-core-g, lynx-core-h, lynx-core-i, lynx-core-j, lynx-downgrade, lynx-dsp, lynx-dsp-b, lynx-dsp-c, lynx-dsp-d, lynx-dsp-e, lynx-dsp-f, lynx-editors, lynx-effect-registry, lynx-engine, lynx-engine-d, lynx-engine-e, lynx-engine-f, lynx-engine-g, lynx-engine-h, lynx-engine-i, lynx-engine-j, lynx-formats, lynx-formats-d, lynx-formats-e, lynx-fx, lynx-instruments, lynx-midi, lynx-oracle-tests, lynx-parity, lynx-plugin-c, lynx-plugin-d, lynx-plugin-e, lynx-pluginmodel, lynx-platform, lynx-platform-b, lynx-platform-d, lynx-platform-e, lynx-tools, lynx-tools-d, lynx-tools-e, lynx-ui-b, lynx-ui-c, lynx-ui-d, lynx-ui-e, lynx-ui-f, lynx-ui-g, lynx-ui-h, lynx-ui-i, lynx-ui-j, lynx-ui-k, lynx-ui-l, lynx-ui-m, lynx-ui-n, lynx-ui-o, lynx-ui-p, lynx-ui-q, lynx-ui-r). One subagent per crate; skip duplicates (one agent per crate, 64 agents total including one workspace compile-fixer and one status auditor).

Prompt template for each agent:

"Continue in /home/kenneth/LYNX-SHARE/rust. Task: in crate(s) <CRATE> ONLY, port the next unported pure-logic C++ behavior (per that crate's PORTING.md/coverage gaps; do not touch other crates). No stubs, no todo!(), no unimplemented!(). Keep `cargo test -p <crate>` green (or at least do not introduce compile/test failures); add C++-derived tests from matching tests/*Tests.inc. Report: files ported, tests, output, remaining."

Rules:
- Scope strictly to your assigned crate(s); no cross-crate edits.
- Never leave stubs/todo!/unimplemented!().
- After finishing a batch, immediately re-task the same session with the next gap.
- If the crate's tests cannot run because a dependency is broken, do not edit that dependency; note the blocker and continue with another crate's work if you have no in-scope work.
- If the workspace has a green build, end your report with the exact `cargo test -p <crate>` output summary.

Re-task idle sessions immediately. Do not wait for user input.
