- Fuzzing (scripts/fuzz_live.py fixtures/scenes/lamps2d fast 19 700): with a dozen terrain components a shot waits 5 to 18 s in finish_waiting. Limit how many lands are made at once, nearest first, and answer with what is there.
- A terrain whose place is 1e30 away (set *.place.position-=1e30) picks so many squares that they take 3.3 GB on the GPU. Beyond some distance there should be none, and in no case more than a fixed number.
- Fuzzing (shapes, seed 71): the land took 300 ms in every tick though nothing was edited. Probably a body that flies
  at many km/s, so that `choose_solid` wants new squares in each tick. Make squares in the tick only for what moves
  slower than ~300 m/s; let workers make the others.
