# Aero engine: for AI agents

- Plan and reasons: `docs/ENGINE-PLAN.md`. New engine: `engine/`. The older OpenGL game: `source/rattle-port`, `live/`.
- Before writing engine code, read `.claude/skills/rattle-rust/SKILL.md` and `.claude/skills/engine-crate/SKILL.md`. Together they are short.
- From `engine/`: `cargo aero check CRATE` tests one crate with both compilers.
- Change only the folders that your task owns. Never edit `../runs`, `../development`, or the Rattle toolchain.
