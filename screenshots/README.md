# Screenshots

Renders produced by `anox-render` and `anox-game` from real retail game data
(`zordos.bsp`), in milestone order. Images first (two per row); per-image
notes follow below.

Back to [project README](../README.md).

| | |
| --- | --- |
| ![Untextured map geometry](01-zordos-flat-shaded.png) | ![Textured map geometry](02-zordos-textured.png) |
| ![Isolated model render](03-barrel-model-isolated.png) | ![Model placed in scene](04-zordos-with-model-in-scene.png) |
| ![Lightmapped interior scene](05-zordos-lightmapped.png) | ![Populated interior scene](06-zordos-populated.png) |
| ![Skinned CTC characters in scene](07-ctc-characters-in-scene.png) | ![OneGate skybox, submodels, and ATD textures](08-onegate-skybox-submodels-atd.png) |
| ![CTC animation playback and morph blending](09-ctc-animation-playback-and-morph.png) | ![Interactive viewer overview](10-interactive-viewer-overview.png) |
| ![Interactive viewer in Zordo's Gun Shop](10-interactive-viewer-gunshop.png) |  |
| ![Real walking physics, dark corridor](11-walking-physics-corridor.png) | ![Real walking physics, Zordo's Gun Shop](11-walking-physics-gunshop.png) |
| ![Paired double blast door closed](12-door-closed.png) | ![Paired double blast door open](12-door-open.png) |
| ![APD1 particle emitters in populated scene](13-particles-in-scene.png) | ![2D HUD, PCX font, and APE dialogue overlay](14-hud-dialogue-overlay.png) |
| ![Interactive live window HUD and NPC dialogue](15-interactive-npc-dialogue.png) | ![Playable tactical turn-based battle arena](16-tactical-battle-arena.png) |
| ![Cinemachronox cutscene director balcony flyby](17-cinemachronox-balcony.png) | ![Cinemachronox cutscene close-up with live 3D lip-sync](17-cinemachronox-lipsync.png) |
| ![MDA HEAD bone facial morphs and ATD eye compositing](18-mda-head-morphs.png) | ![Interactive Fatima Life Cursor 5-tab pause menu](19-fatima-pause-menu.png) |
| ![Live 44.1 kHz stereo audio mixer and jukebox visualizer](20-audio-mixer-jukebox.png) |  |
| ![Save-game before](21-save-before.png) | ![Save-game elsewhere](21-save-elsewhere.png) |
| ![Save-game restored](21-save-after-load.png) |  |
| ![Approaching a monster encounter trigger](22-encounter-exploring.png) | ![Live tactical battle mid-fight](22-encounter-battle.png) |
| ![Resumed exploration after the fight](22-encounter-resumed.png) |  |
| ![Fatima Items tab showing real battle loot](23-loot-items-tab.png) |  |
| ![Fatima MysTech tab with a real owned device equipped](24-mystech-equipped.png) | ![Live battle casting the equipped MysTech device](24-mystech-battle.png) |
| ![Auto-triggered intro cutscene playing](25-intro-cutscene.png) | ![Resumed exploration after the cutscene ends](25-intro-resumed.png) |
| ![Fatima Party tab with Dr. Rho Bowman swapped in](26-party-swapped.png) | ![Live battle fielding the swapped-in party](26-party-battle.png) |
| ![Fatima Quests tab without fabricated quest advancement](26-quest-progress.png) | ![v15 MD2 multi-skin surface groups and tag-attached weapon](27-md2-multiskin-and-tags.png) |
| ![Retail shop overlay over Zordo's Gun Palace](28-shop-zordos.png) |  |
| ![func_train dock elevator parked at floor 4 after a PathTarget+Target ride](29-train-elevator-top.png) | Animated trains, dialogue camera, `LoadApe` multi-file dialogue & multi-party scripting (Milestone 29, verified via `--train-demo`): APE `PathTarget` now names the `path_corner` the next fired `func_train` travels to (retail's `PathTarget corner4` + `Target docktrigger` pairing), trains animate/collide at live offsets, carry a standing player along for the ride (`standing_on_train`, verified against both a unit test and the real `dockelevator`), and fire arrival `sequence` switches; `SetFocus`/`cam_from`/`cam_to`/`cam_zip`/`cam_restore` externs plus each window's cam fragment drive a live dialogue camera while talking; `LoadApe` loads secondary `.ape` files (sendernet/pooper/countdownclock/...) and dialogue routes across files by owning window id; `create_party`/`set_party_members`/`activate_party`/`operate_on_party`/`move_party_to_point` scripting operates a real multi-party registry persisted in saves; worldspawn `sequence` map-entry switches execute at map load (whitelisted: trains/`LoadApe`/ambient/music/camera). The demo runs bricksb's retail `PathTarget corner4` + `Target docktrigger` through the real effect pipeline - the dock elevator arrives at the +1792 top stop (before: `29-train-elevator-rest.png`) |
| ![Ox arcade title screen with real CreateAPE2DControl START/QUIT buttons](30-minigame-ox.png) | ![Bugaboo space-shooter live gameplay with player ship and shot](30-minigame-bugaboo.png) |
| ![Pooper maze-chase live gameplay with player, loot pickup, and ghost enemy](30-minigame-pooper.png) | ![Zong's real Pong-style court - both paddles, the ball in play, live 0-0 score](30-minigame-zong2.png) |
| ![Hex Core recipe ready to craft](31-hexcore-ready.png) | ![Crafted MysTech device in the Fatima menu](31-hexcore-crafted.png) |
| ![Free-form custom Hex Core device assembly](32-hexcore-custom-ready.png) | ![Crafted custom multi-function device equipped](32-hexcore-custom-crafted.png) |

## Notes

- `01-zordos-flat-shaded.png` — Untextured, flat-shaded map geometry

- `02-zordos-textured.png` — Real decoded textures applied

- `03-barrel-model-isolated.png` — A `.md2` prop model rendered on its own

- `04-zordos-with-model-in-scene.png` — The same model placed in the map at a real `info_player_start` entity origin (flat-lit, before
                                        filtering trigger submodels)

- `05-zordos-lightmapped.png` — Baked RGB BSP lightmaps + worldspawn/surface filtering (real neon lighting, trigger wall removed)

- `06-zordos-populated.png` — Full populated map scene: 71 entities resolved via `entity.dat`/`.mda` + `11-10-11` MD2 vertex
                              precision + alpha cutout & translucent display glass

- `07-ctc-characters-in-scene.png` — Skeletally skinned `.ctc` (`SMDL`) party characters (Stiletto, Sly Boots, Grumpos) rendered inside
                                     populated Zordo's Gun Shop

- `08-onegate-skybox-submodels-atd.png` — OneGate Shuttle Station (`onegatestn.bsp`): 6-face cubemap skybox (`GRAPHICS.dat`), 78 visible brush
                                          submodels, and `.atd` animated/procedural textures
                                          (`ANACHRONOX TOURS`, `POOPER`, `myst_proc1`)

- `09-ctc-animation-playback-and-morph.png` — Sly Boots mid-`talk_a` animation (adjacent-keyframe interpolation) with the `1_Mouth_A` facial morph
                                              blended in

- `10-interactive-viewer-overview.png` — Live interactive viewer, free-fly camera, real `winit` window + PVS-culled draw calls

- `10-interactive-viewer-gunshop.png` — Same live session, different room (fewer PVS-visible faces drawn here) - both frames captured via
                                        `--flythrough`'s scripted waypoints, not a static camera

- `11-walking-physics-corridor.png` — Real Quake-style walking physics (gravity + `trace_box` swept-box collision), not a scripted camera
                                      - reached by walking toward real entity origins

- `11-walking-physics-gunshop.png` — Same walking-physics session, a different room reached by actually navigating there

- `12-door-closed.png` — Proximity-triggered solid doors (`ballotine.bsp` `POOL 2` paired `"team"` double blast doors):
                         sealed shut and blocking swept player collision

- `12-door-open.png` — Exact same viewpoint after walking into proximity: both halves smoothly slide apart into the walls,
                       allowing the player to walk straight through into the vaulted tunnel beyond

- `13-particles-in-scene.png` — Real `PARTICLES.dat` `.apd` emitters (`fatima_appear.apd`, `343\blue_mystech.apd`,
                                `343\intro_jet_yellowbig.apd`,
                                `jake\cineend\bob_spawn_explosion_purple.apd`) rendered with
                                additive & alpha billboard pipelines and depth occlusion alongside
                                Sly Boots and Stiletto inside populated Zordo's Gun Shop

- `14-hud-dialogue-overlay.png` — 2D HUD & live dialogue overlay: real `GRAPHICS.dat` party plaques (`.tga`), `.pcx` icons & 16×16
                                  bitmap font (`fonts\anox12new.pcx` via `anox-gfx`), floating
                                  Fatima/MysTech HUD bar, and live dialogue parsed from
                                  `GAMEFLOW.dat :: zordos.ape` (`anox-ape`) composited over the 3D
                                  scene

- `15-interactive-npc-dialogue.png` — Live interactive windowed viewer (`examples/interactive.rs` `--dialogue-demo`): walking up to
                                      Zordo's counter triggers live `GAMEFLOW.dat :: zordos.ape`
                                      dialogue (`[E] NEXT (1/7)` / `[ESC] CLOSE`) alongside the
                                      persistent `OBJECTS.dat :: playerparty.gdb` party HUD and
                                      `GRAPHICS.dat` plaques/icons/toolbar rendered by
                                      `LiveRenderer`

- `16-tactical-battle-arena.png` — Live tactical turn-based battle (`examples/interactive.rs` `--battle` / `--battle-demo` on
                                   `bricksd.bsp` + `BATTLE.dat :: bricksd1.bed`): skinned `.ctc`
                                   party (`BOOTS`, `STILETTO`, `GRUMPOS`) facing two `OBJECTS.dat`
                                   Gorian Drug Runners (`ai\Gorian_Drug_Runner.txt`) with live ATB
                                   gauges, tactical `alisttext` node movement, and real-time
                                   `PARTICLES.dat` Blue MysTech VFX (`LiveRenderer::set_particles`)

- `17-cinemachronox-balcony.png` — Live Cinemachronox cutscene director (`examples/interactive.rs` `--cine` / `--cine-demo` playing
                                   `SCRIPTS.dat :: bricksd_intro.s` on `bricksd.bsp` at `t=3.5s`):
                                   `The Director` camera & `Focus` Hermite splines framing the
                                   flying hovercar (`ob_car2a`), armored guard, and 12 dynamically
                                   spawned `.ctc`/`.mda`/`.md2` actors with live `.apd` particle
                                   emitters

- `17-cinemachronox-lipsync.png` — Same live `bricksd_intro.s` cutscene at `t=33.35s`: `Camera 1` closes in on Sly Boots as
                                   `playdialogue=dialog/boots/boots_scene4_l1.scn` drives Boots's
                                   actual 3D `.ctc` mouth vertices (`1_Mouth_A`) in real time from
                                   `SOUND.dat :: boots_scene4_l1.lip` via
                                   `LiveRenderer::update_model_vertices`

- `18-mda-head-morphs.png` — `.mda` `headtri` + `$BONE` + `$MRPH` facial morphs and `.atd` `wait < 0` animated-eye compositing
                             (`newface\boots\boots.mda` in populated Zordo's Gun Shop): neutral
                             frame 0 (left), `mp08+ex04` speaking mouth + angry brow on frame 0
                             (center), and `mp09+ex02` tracking Boots's rotated head cleanly on
                             gesture frame 81 (right)

- `19-fatima-pause-menu.png` — Interactive 5-tab **Fatima Life Cursor** pause menu (`[Tab]` / `[M]` or `--menu-demo` over populated
                               `zordos.bsp`): live browser for retail `OBJECTS.dat` Party (7),
                               Quests (210), MysTech (56), Items (389), and `GAMEFLOW.dat` Fatima
                               Glossary (57 lore entries) with `GRAPHICS.dat` Fatima icon, party
                               plaques, and `fonts\anox12new.pcx`

- `20-audio-mixer-jukebox.png` — Live **Anachronox Audio Engine** (`anox-sound` + `examples/interactive.rs --audio-demo` over
                                 populated `zordos.bsp`): pure-Rust `symphonia` MP3 + RIFF/WAVE
                                 decoding (1,106 MP3 + 1,935 WAV validated), 44.1 kHz stereo
                                 multi-voice `AudioMixer` simultaneously mixing retail
                                 `MUSIC/MP3/SomthinNew.mp3` BGM and
                                 `SOUND/dialog/boots/mp3/boots_scene4_l1.mp3` (22 kHz resampled)
                                 with live 16-band spectrum analyzer, oscilloscope waveform, stereo
                                 L/R VU meters, and non-blocking `pw-cat` output

- `21-save-before.png` — Save/load (`examples/interactive.rs` `[F5]`/`[F7]`/`--load`, verified via `--save-demo`): player
                         stands in `zordos.bsp` and quicksaves

- `21-save-elsewhere.png` — Player has since switched to a different real map (`onegatestn.bsp`, exactly like a live
                            `trigger_changelevel` crossing would)

- `21-save-after-load.png` — Quickload reads the save back, detects the map no longer matches, reloads `zordos.bsp`, and restores
                             the exact saved eye position - pixel-identical to the first frame above
                             (distance from original: `0.0000` units)

- `22-encounter-exploring.png` — Auto-triggered battle encounters (`examples/interactive.rs`, verified via `--encounter-demo`):
                                 walking real physics toward a real `monster_agoon` BSP entity in
                                 `bricksd.bsp`

- `22-encounter-battle.png` — Crossing the proximity trigger starts a real `BattleState` fight in place - Boots casts Blue MysTech
                              on Ppaki, who goes down ("PPAKI KO")

- `22-encounter-resumed.png` — The fight resolves back to walking mode: combatant models are stripped from the scene, the
                               `LiveRenderer` is rebuilt, and the player keeps exploring
                               `bricksd.bsp`

- `23-loot-items-tab.png` — Persistent party inventory (verified via `--loot-demo`): winning the `bricksd1.bed` encounter rolls
                            its real `OBJECTS.dat` `battle_drop` reward table (`anox-gdb`'s new
                            `DropEntry` parser) into actual owned state, shown live in the Fatima
                            **Items** tab - `HEALGREASE PLUS x2` and `680 CREDITS` here, not the old
                            static item catalog - and carried through `save_game`/`load_game`

- `24-mystech-equipped.png` — MysTech as a real gameplay mechanic (verified via `--mystech-demo`): the Fatima **MysTech** tab now
                              marks owned/equipped real `OBJECTS.dat` `#mystech` devices
                              (`anox-gdb`'s new `mystech_element`/`mystech_tier` classifiers) -
                              `FREEZECUBIST [EQUIPPED]` here, pressed via `[ENTER] EQUIP OWNED`

- `24-mystech-battle.png` — The `[2] MYSTECH` battle command now reads the real equipped device instead of a hardcoded
                            always-Blue-MysTech cast - Boots uses `FREEZECUBIST (FREEZE)` for `200
                            DMG` (its real `buy_value`-derived damage), instantly downing Gorian
                            Drug Runner #1

- `25-intro-cutscene.png` — Auto-triggered intro cutscenes (verified via `--intro-demo`): entering `bricksd.bsp` now auto-plays
                            its real `SCRIPTS.dat :: bricksd_intro.s` Cinemachronox script (found by
                            `cine_intro_for_map`'s real `<map>_intro.s` naming convention) with zero
                            explicit `--cine` script name, reusing the exact same
                            `cine_render`/`cine_trigger_voices` logic `--cine`/`--cine-demo` already
                            use

- `25-intro-resumed.png` — Once the 36.3s cutscene ends, its 12 spawned actor models are stripped back off the scene, the
                           `LiveRenderer` is rebuilt, and control returns to normal walking - the
                           cinematic letterbox/HUD is gone and the real party HUD
                           (Boots/Stiletto/Grumpos) is back

- `26-party-swapped.png` — Active-party swapping (verified via `--progress-demo`): the Fatima **Party** tab now browses all 7
                           real `OBJECTS.dat :: playerparty.gdb` members (not just
                           Boots/Stiletto/Grumpos) and swaps any of them into battle via `[ENTER]
                           SWAP INTO PARTY` - Dr. Rho Bowman `[ACTIVE]` here, Grumpos dropped

- `26-party-battle.png` — The swap is real, not just inventory state: Rho is actually fielded in the live `bricksd1.bed`
                          battle with his own dedicated `rho\rho.ctc` skeletal model and stats,
                          fighting alongside Boots and Stiletto to a `VICTORY`

- `26-quest-progress.png` — Quest-trigger safeguard (`--progress-demo`): map entry and unrelated battles still do not fabricate
                            dialogue quest progress. The live dialogue now follows BSP NPC
                            `sequence` entrypoints; retail `npc_limp` sequence `9:3201` routes
                            through `bricksd.ape` switch `93201`'s `MET_CHARLIE` condition to
                            Boots's `93235`, then switch `93240` updates `Know About Sock` / `Have
                            Sock For Eddie`. APE variables, quests, and literal inventory/money
                            effects persist through save/load. The retail Tours-to-Bricksd flow is
                            reproducible with `cargo run -p anox-game --release --example
                            validate_ape_dialogue -- /path/to/anoxdata`. NPCs lacking sequence links
                            use speaker matching; the remaining engine effects now execute live
                            (Milestones 28-29, below).

- `27-md2-multiskin-and-tags.png` — v15 `.md2` multi-skin surface groups & tagged-surface weapon attachment (`anox-md2` +
                                    `anox-render`): decoded the 96-byte extended MD2 header,
                                    per-skin `glcmds` strip counts with full-precision float UVs
                                    (349 multi-skin models, 2,812 surface groups), and 3,656 12-byte
                                    tagged-surface records across all 1,953/1,953 retail `.md2`
                                    models. Rendered in populated Zordo's Gun Shop: 2-skin Grumpos
                                    (`newface\grumpos\grumpos.mda`), 2-skin Stiletto
                                    (`newface\stiletto\stiletto.mda`, fixing both hair-on-body
                                    single-skin rendering and 32×32 coarse `texcoords`
                                    quantization), and 2-skin combat Sly Boots
                                    (`newface\boots\model\boots_com.md2`, frame 222 `atak5_b_066`)
                                    aiming his 2-skin `boots\gun_a.md2` pistol locked cleanly into
                                    his right hand via `Weap_A` <-> `glue_a`
                                    (`TagFrame::attach_transform`)

- `28-shop-zordos.png` — APE engine-effect execution (Milestone 28, verified via `--shop-demo`): dialogue steps' previously
                         discarded `ApeEffect`s now execute live - retail shops built by the real
                         `shop_create`/`shop_add_object`/`shop_picture`/`shop_slogan`/`shop_start`
                         extern sequence (buy/sell at real `OBJECTS.dat` `buy_value`/`sell_value`
                         prices against persistent credits/inventory, `shop_start 6:0110`'s return
                         flow resuming dialogue on close), APE `map` console transitions and
                         `battlestart`, queued `playscene`/`chainscripts` cutscenes,
                         looping/one-shot ambient Cinemachronox scripts in exploration,
                         `playsound`/`loopsound`/`playlevelmusic` audio, legacy
                         `setmusicdir`/`loadmusicseg`/`playmusicseg`/`stopmusicseg` resolved
                         natively first — a real on-disk DirectMusic `.sgt` is decoded and rendered
                         offline in `anox-sound` (sequence/style expansion, DLS sample voices or GM
                         fallback synth, segment loop-region playback through the mixer) — with the
                         matching GOG MP3 track as fallback (the GOG install contains no `.sgt`
                         payloads), party verbs (`add_npc_to_party`/`set_party_leader`/...), door
                         `Target`s, and anchored `np`/`npsimple` particle emitters. The demo
                         executes Zordo's retail switch `6:0105`, buys a `HealGrease` for its real
                         12 credits, sells it back, and screenshots the overlay

- Animated trains, dialogue camera, `LoadApe` multi-file dialogue & multi-party scripting (Milestone
  29, verified via `--train-demo`): APE `PathTarget` now names the `path_corner` the next fired
  `func_train` travels to (retail's `PathTarget corner4` + `Target docktrigger` pairing), trains
  animate/collide at live offsets, carry a standing player along for the ride (`standing_on_train`,
  verified against both a unit test and the real `dockelevator`), and fire arrival `sequence`
  switches; `SetFocus`/`cam_from`/`cam_to`/`cam_zip`/`cam_restore` externs plus each window's cam
  fragment drive a live dialogue camera while talking; `LoadApe` loads secondary `.ape` files
  (sendernet/pooper/countdownclock/...) and dialogue routes across files by owning window id;
  `create_party`/`set_party_members`/`activate_party`/`operate_on_party`/`move_party_to_point`
  scripting operates a real multi-party registry persisted in saves; worldspawn `sequence` map-entry
  switches execute at map load (whitelisted: trains/`LoadApe`/ambient/music/camera). The demo runs
  bricksb's retail `PathTarget corner4` + `Target docktrigger` through the real effect pipeline -
  the dock elevator arrives at the +1792 top stop (before: `29-train-elevator-rest.png`)

- `30-minigame-ox.png` — APE mini-game 2D control rendering & per-member weapon equip (Milestone 30, verified via
                         `--minigame-demo`): `anox-ape` evaluates a window's image/`xyprint`
                         fragments and `func_*`/`$var$` builtins live from current gamevars, and
                         `anox-game` renders them plus real
                         `CreateAPE2DControl`/`RegisterPic`/`DrawPic` 2D controls through the same
                         `LoadApe` + cross-file `goto 50000:1` routing the walking runtime already
                         used (deferred since Milestone 29). `--minigame <name>` plays any of the
                         four real retail arcade files (`pooper`/`bugaboo`/`ox`/`zong2`) live with
                         real mouse/keyboard input; `--minigame-demo` scripts a verification pass.
                         Here, `ox`'s real title screen renders its own `START`/`QUIT`
                         `CreateAPE2DControl` buttons under a live cursor, and `bugaboo`
                         (Space-Invaders-style "THE BUGABOOS ARE COMING") reaches real moving
                         gameplay (ship, shot, 1UP/HIGH SCORE HUD)

- `30-minigame-bugaboo.png` — Retail `equip_item <name>` now resolves a real `OBJECTS.dat` weapon's damage (including float `hp=`
                              values) onto the equipping party member instead of being a
                              silently-ignored verb, verified against a real catalog weapon (`Old
                              Vistin Pistol`) before each demo run

- `30-minigame-pooper.png` — `pooper`'s maze-chase gameplay (Pac-Man-style) reaches real moving sprites too - player, a pickup,
                             and a pursuing ghost enemy, all driven by the same evaluated-image
                             pipeline, not `CreateAPE2DControl` (`ox`'s path)

- `30-minigame-zong2.png` — `zong2`'s stuck "[ESC] To Exit" screen traced to a real `anox-ape` `Gosub`-into-window interpreter
                            bug (not a rendering gap, nor the `assign` verb first suspected):
                            `zong2` calls `Gosub "50000:28"` on a `#window` id to show a help
                            screen, non-blocking by design (its calling switch keeps running the
                            same tick) - the first fix (treat it like `Goto`) broke that
                            non-blocking contract and still looped forever; the real fix records the
                            pending transition and lets sibling statements keep running. Getting all
                            the way to live gameplay also needed an `anox-game` window call/return
                            stack (`ApeDialogueSession::return_stack`, resuming via `refresh_window`
                            rather than re-entering) plus generic click/confirm-to-continue input.
                            Surveyed and fixed project-wide (not a zong2-only patch, 170 real call
                            sites across 41 files); zero regressions (full `anox-ape` validator +
                            the deeper Tours-to-Bricksd quest-flow validator, all tests). `zong2`'s
                            ball/paddle `DrawPic` calls only fire for ~10 real frames before a
                            scored point stops drawing until the round ends - the scripted demo's
                            screenshot trigger was re-keyed on the *dynamic*
                            `runtime.drawn_pics`/`ape2d_controls` state (not a window's
                            always-present static `images`, which fires too early on
                            `bugaboo`/`pooper`'s intro splash) to actually land inside that window.
                            `zong2` now plays a full round end-to-end and its real court renders:
                            both paddles, the ball, live `0-0` score

- `31-hexcore-ready.png` — Hex Core crafting (`--hexcore-demo`): the Fatima MysTech tab lists real elemental-device recipes,
                           exact required function/node beetles, owned counts, unlock state, and the
                           selected Elementor Host

- `31-hexcore-crafted.png` — Crafting consumes the `Function1a` beetle and each real `HexNode*` requirement, preserves the host,
                             and adds a real `#mystech` item that can be equipped and used in
                             battle; APE `getbug` rewards and selected host persist through saves

- `32-hexcore-custom-ready.png` — Free-form Hex Core crafting (Milestone 32): the tab's CUSTOM DEVICE row assembles your own device on
                                  any owned host — one beetle per function group (Freeze+Poison
                                  shown) plus per-color hex-node fills, with tier derived from total
                                  beetles (retail totals 2/3/9/22/34), CobaltCrawler wildcards
                                  covering shortfalls, and structured custom devices persisting
                                  through saves

- `32-hexcore-custom-crafted.png` — The crafted `Custom Freeze/Poison (great)` equips through the same slot as retail slags, with
                                    multi-function bonus damage/energy in battle; `--hexcore-demo`
                                    phases 2-3 verify the full custom flow live
