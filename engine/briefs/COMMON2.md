# Second round: read first

The project's drive has disconnected. Until it is back, everybody works in the copy at `/home/amrhares/engine-work/aero-dream` on the internal drive. Never write to `/run/media/amrhares/DATA`, and don't try to mount, reset or repair it.

1. Your notes from the first round are in `engine/notes/`. Read them, `.claude/skills/rattle-rust/SKILL.md` and your brief. Read code only where you need it.
2. In `engine/`: `export CARGO_TARGET_DIR=$PWD/target/AREA CARGO_BUILD_JOBS=4 CARGO_NET_OFFLINE=true CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_RELEASE_DEBUG=0` with your area's name. The disk has 13 GB left in all: stay under 1.5 GB, and delete what you built when you finish.
3. The Rattle compiler is missing for now, so `cargo aero` can't work. Use `cargo test -p CRATE` and keep to the skill's rules. If `engine/.aero/sdk/rattle` appears, run `cargo aero check CRATE` too. Say clearly in your report what Rattle hasn't checked.
4. Edit only the crates that your brief names, plus your notes. Create a crate's `src/lib.rs` before its `Cargo.toml`, in the same command: a folder without a manifest breaks everybody's build.
5. No `git` command that changes something. No path from `/run/media` or `/home` in code: use paths relative to the crate.
6. Write your own code. Don't copy from other engines or libraries, and download nothing.
7. Tests are how your work is judged. In the first round `image2D` didn't compile, because the tests only used `uimage2D`. Test each feature as a game would use it, against a slow simple version where one can exist, and with damaged and extreme input.
8. Work through the whole brief before you stop. Report failures honestly: numbers you measured, what you didn't test, what is still weak.
9. Files up to 500 lines, lines up to 110 characters. Plain names, short comments on why.
