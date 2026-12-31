---
name: aero-production
description: Plan and run the making of a whole game in Aero, from the first idea to a release, alone or with a team of agents - in which order, what is made in Blender and what in Aero, how work is checked, and how to keep time and tokens low. Use when somebody asks for a complete game or a large part of one, not for a single change.
---
# Making a whole game

Learned on a whole game of three stages and a boss. Each rule here cost time before it was one.

## Order
1. **One corner, finished.** Thirty seconds of play in one place at final quality: hero, one enemy, one street, light, sound. Show it to the owner. Everything later copies this corner. Three stages in flat colours first had to be done again.
2. **The feel** in a bare room: movement, camera, hits, the one crazy moment of the game. Boxes are fine here, and only here.
3. **Wide:** the other places, enemies, the boss. Each piece arrives finished (model, clips, texture, sound, how it breaks) and not in layers over the whole game.
4. **Fill:** something to use, break or react every few metres on both sides. Empty places are what players notice first after textures.
5. **A critic** who built none of it watches every stage as a player and lists the ten worst things. Fix, then again.
6. **Release:** builds for each system started on that system, options, credits, licences.

## Who does what
- **Blender:** characters, vehicles, props and all acted movement. Skill `aero-blender`. Finished there, then imported once.
- **Aero:** ground, walls, breaking, light, physics, rules, sound. Skill `aero-game`. A limit of the engine is fixed in the engine, on a branch, and not worked around in the game.

## Checking
- **Look.** A picture after each change that can be seen, a film for each that moves, from the player's camera. In a sample of 390 calls agents looked only 41 times, and cheap-looking work passed as done.
- Lowest graphics level first: it's what most players get, and one picture takes a second.
- Films get all layers of the sound, or people judge music that isn't in the game.
- "Finished" means: seen in the game, by somebody else than its maker, on the lowest level, at full speed. Until then say what is there and what isn't.
- Show the owner something every hour: before and after, side by side.

## A team that doesn't wait
- **Small jobs.** One agent, one result, done before its context reaches 250,000 tokens. 97 % of that game's tokens were agents reading their own history again, the engine itself took about 820 a use.
- **Two or three agents on 4 cores.** Five made each other wait: two thirds of their time went into waiting for tools, half of that for starting and testing the game.
- **Own machine** for what stands alone (a character, the engine's light). It hands over files, a side-by-side picture and one page of notes.
- One owner for each folder. Names that two share stand in one file (`docs/contracts.md`).
- Keep a tenth of the money for the critic's findings and the release.

The open game is for placing and tuning. Who writes code or measures works in a copy. How agents share it: skill `aero-team`.
