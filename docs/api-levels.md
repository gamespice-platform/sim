<p align="right"><a href="../README.md">← Back to README</a></p>

## API levels

What each `LEVEL` in [gs_sim_api.gd](../addons/gs_sim/gs_sim_api.gd) added. The bumping rule is on GameSpice Core's `GSAddonApi`.

| Level | Added |
|---|---|
| 1 | everything up to v0.2.53. |
| 2 | the native modules added since v0.2.53, and a threaded web module (gs_sim.threads.wasm) that runs calls from worker threads. |
| 3 | GSSimNetHistory. |
| 4 | GSSimHullView. |
| 5 | GSSimDemoTake. |
| 6 | GSSimSpawnSpread. |
| 7 | GSSimWorld.set_flat_walls and shots_until, GSSimRosterWalk, GSSimRosterGuns, GSSimRosterTurn. |
| 8 | GSSimNetPullRoster, GSSimRosterBots. |
| 9 | GSSimDoorState, GSSimCatching, GSSimBotWalk. |
| 10 | GSSimCoursePose, GSSimCourseBots. |
| 11 | GSSimCourseDeck, GSSimCourseWalk. |
| 12 | GSSimRosterSetup, GSSimRosterReads. |
| 13 | GSSimUnlagShown. |
| 14 | GSSimStandInLegs, GSSimStandIns, GSSimPropBoxes. |
| 15 | GSSimCrowdStep.knot, victim and around. |
| 16 | GSSimBusRoads, GSSimBusStreets, GSSimBusLookout. |
| 17 | GSSimCopter. |
| 18 | GSSimHullVolumes.add_effect, GSSimHullRider, GSSimRideBook, GSSimGuideLine, GSSimZoneIndex. |
| 19 | GSSimHungerLevel; GSSimHunger.mergers, wedged, touching and hunter_contacts. |
| 20 | GSSimPlaylot.near_bodies, near_nodes, drive, look_at and hold_rope. |
| 21 | GSSimBotRows; GSSimBotMind.row_load, row_settle, row_road and row_intent. |
| 22 | GSSimWorld.step_roster_lamps. |
| 23 | GSSimWornPose. |
| 24 | GSSimNavRoute; GSSimBotMind reads "later" in a route answer. |
| 25 | GSSimNetPullRoster.code_fittings. |
| 26 | GSSimWorld.set_guest, remove_guest, pose_guests and stale_targets. |
| 27 | GSSimSpawnSight; GSSimRosterReads.living. |
| 28 | GSSimRosterReads.bodies. |
| 29 | GSSimKillViewBatch.watch, take and took (settle, write, record, record_told and due went with 225: take writes the rows itself). |
| 30 | GSSimFigureSteps.bind_mind and minds. |
| 31 | GSSimCourseDeck.drive and pose. |
| 32 | GSSimHazards.hop and wait. |
| 33 | GSSimRagdollPose.note_between, forget_between, pose_between and between_at. |
| 34 | GSSimZombieBody. |
| 35 | GSSimRemoteRender.crowd_arm, crowd_drop, crowd_tag, crowd_step, crowd_work and crowd_armed. |
| 36 | GSSimWorldAwake.set_reload_dip. |
| 37 | GSSimSpawnWatch. |
| 38 | GSSimPosedBox.body_slide, pulled_cut, cut_depth. GSSimFigureSteps.limits_body, lower_told. |
| 39 | GSSimRosterTurn.run. |
| 40 | GSSimFrameTree, GSSimRoundView, GSSimKnifeView. |
| 41 | GSSimRemoteRender.keep_tag; GSSimPresentLod.set_always_shown. |
| 42 | GSSimBotSeats (later also `plain_intents`), GSSimBotSeat (later also `sync_brain`, `brain_intent`, `settle_brain`), GSSimBotMind.row_told. |
| 43 | GSSimFigureSteps.hold_rig, GSSimFigureSteps.rigs. |
| 44 | GSSimRemoteRender.crowd_clip_arm, crowd_clip_drop, crowd_clips. |
| 45 | GSSimShotTrace. |
| 46 | GSSimFlagView, GSSimTagJudge, GSSimKillLens. |
| 47 | GSSimNetCore.submit_ledger, finish_ledger, export_ledger. |
| 48 | GSSimNetPullRoster.own_copies. |
| 49 | GSSimBotSeats.jobs_due, .row_jobs and GSSimBotMind.row_job. |
| 50 | GSSimGunWall, GSSimRoomRays. |
| 51 | GSSimDropClock.nearest, GSSimDropClock.count, GSSimDropRays.bounds. |
| 52 | GSSimToySwings, GSSimToyPush.tend, rests, set_rests, rested_at. |
| 53 | GSSimAirPose; GSSimFigureMind.API 2 (flags bits 17 and 18, the clips of a body off the floor). |
| 54 | GSSimBotSeats.floor_due. |
| 55 | GSSimWeaponPose. |
| 56 | GSSimReloadSequence. |
| 57 | GSSimViewHands. |
| 58 | GSSimViewArms.reach_pass, reach_release. |
| 59 | GSSimNpcAiRing. |
| 60 | GSSimBotMind.row_marks, set_walkable. |
| 61 | GSSimZombieLegs. |
| 62 | GSSimCreaturePose, GSSimBugPose. |
| 63 | GSSimZombieBody.walk. |
| 64 | GSSimHungerLevel.draw_scatter. |
| 65 | GSSimWorld.begin_objectives, GSSimObjectives.keys_at. |
| 66 | GSSimViewArms.aim_hands, seat_hands, sway; GSSimGunSpring, GSSimWeaponCycle, GSSimViewReload. |
| 67 | GSSimBodyTurns, GSSimFalls.under, GSSimRosterTick.refusals; GSSimWorld.set_wall_rules, set_wall_hands and a weapon row's wall_row. |
| 68 | GSSimRosterBots.guns, .gather. |
| 69 | GSSimAhead, GSSimSurfCache.set_moves. |
| 70 | GSSimRosterBots.set_surf. |
| 71 | GSSimRagdollPose.cones, brake_cones, reaches, hold_reach. |
| 72 | GSSimPackPose. |
| 73 | GSSimWorld.set_flags, step_flags; GSSimFlagFlight. |
| 74 | GSSimKillcamRows; GSSimRosterTick starts held modifiers. |
| 75 | GSSimBotSpacing. |
| 76 | GSSimKillcamPoses. |
| 77 | GSSimVolumes.add_masked and near_bits, GSSimCrowdGrid.fill_nodes. |
| 78 | GSSimRagdollPose.links, keep_joined, drives, drive, cap_spins, tip_plank. |
| 79 | GSSimRosterTurn.refusals, take_headed; GSSimMotorBatch.reused_rows. |
| 80 | GSSimVehicleCraft (probe, water, tracked, bike, boat, jet, mounts). |
| 81 | GSSimRosterBots.press. |
| 82 | GSSimFpsBody.move_slide_world. |
| 83 | GSSimRagdollPose.hold_reach_turn, plan_copies and copies_between. |
| 84 | GSSimBotSpacing.drive_made. |
| 85 | GSSimVehicleCraft.step; the craft kernels hold on slopes, a boat's input carries its last vertical speed. |
| 86 | GSSimRosterTurn.places. |
| 87 | GSSimVehicleCraft.tick and mounts_step. |
| 88 | GSSimFigureMind.API 3 (the air state is held over the touch between two hops). |
| 89 | GSSimBotMind.set_places, pick_told and row_waypoint. |
| 91 | GSSimRagdollPose.seed_between (90 was never landed). |
| 92 | GSSimVehicleAnim (vehicle model posing: setup, fire, step). |
| 93 | GSSimRosterTurn.rests and take_rest. |
| 94 | GSSimViewArms.sleeve_glove, sleeve_plane and hold_cuts. |
| 95 | GSSimBotContacts.turns_rows; its setup_views writes a turned view into the table's floats. |
| 96 | GSSimKillcamFires. |
| 97 | GSSimMarkCrowd. |
| 98 | GSSimRosterTick.walk_row. |
| 99 | GSSimRosterTick runs sprint stamina. |
| 100 | GSSimRosterTick runs a motor whose tunables are not its controller's. |
| 101 | GSSimBotContacts.gather_stock and GSSimBotSpacing.stock_state (stock scripts read without a call). |
| 102 | GSSimCell.set_checks_as_upstream and checks_as_upstream. |
| 103 | GSSimVehicleRunOver.step and GSSimVehicleWalker (next, forget, clear). |
| 104 | GSSimDeathEyes. |
| 105 | GSSimRosterTurn.modes (climbing and swimming at the map's volumes). |
| 106 | GSSimRosterGuns.throwers and throwers_of (who holds a throwable). |
| 107 | GSSimSpawnPick.clear_of and nearest_to (spawn sites against friends and earlier picks). |
| 108 | GSSimStatGraph (the bars of a connection overlay, one batch a graph). |
| 109 | GSSimCrowdLook (who lost health since the last look, and the figures a camera may fade). |
| 110 | GSSimFigureTicks.follow and due_between (a far figure that moved has no frame between its clip steps). |
| 111 | GSSimWorldSettled and GSSimWorldAwake.set_wall_probe: a held gun's wall probe without the script. Additive. |
| 112 | GSSimParachute (opening, the hand rule in the roster turns, the canopies). Additive. |
| 113 | GSSimKillcamRows records bodies drawn by their controller's own clock, and refusals says why it leaves one; GSSimHullWorld.sides answers the pairs by side, with no pair callable. Additive. |
| 115 | the helicopter: GSSimVehicleStepper kind 4 (heli) and GSSimVehicleAnim.has_rotor (the rotor source), GSSimVehicleShots.through (walls casts pass). Additive. |
| 116 | vehicle mount rows to the wire, the still command, seat poses, the HUD numbers, GSSimVehicleSound and GSSimVehicleEye. Additive. |
| 117 | GSSimVehiclePilot (begin, looks, found, fly): bot pilots that look where they fly; GSSimFigurePose.brace: both hands on a mounted gun. Additive. |
| 118 | GSSimVehicleDriver.step (the bot ground driver) and GSSimVehicleCrew.look (crew aim and mount arcs). Additive. |
| 119 | GSSimFigureSteps.frame_arm, frame_drop and frames (a settled figure's whole step in one call). Additive. |
| 120 | GSSimRadar.frame and map_mesh (a HUD radar's dots and footprint mesh). Additive. |
| 121 | GSSimAudioSteps marks a landing (tun[6] > 0 reports -2.0) and has steps_marks_landings. Additive. |
| 122 | GSSimCarryState.wall (a gun drawn back from a wall) and GSSimFigureSteps.frame_over (a flinch over a whole step). Additive. |
| 123 | GSSimRagdollPose.after_step (a falling body's passes after its step in one call) and GSSimRagdollFade (a ragdoll's or a broken body's fade). Additive. |
| 124 | GSSimSpectate (which spectators a tick has work for), GSSimShotProof (whether the kept shot rows still name every hitbox set), GSSimHullRows (the hulls a lag-compensated mover stops at), GSSimNetUnsent (players the server stopped sending). Additive. |
| 125 | GSSimWeaponShow.quiet and forget (whether a weapon rig has anything new to tell its models). Additive. |
| 126 | GSSimViewLights.sweep (which of the world's lights a view model's layer takes, now and as they are added). Additive. |
| 127 | GSSimTreeWatch (a script called for the nodes it asked for, not for every node a tree gains), GSSimTagDeclutter.sweep (a crowd's name tags kept off each other), GSSimVolumes.mark and mark_one (the players clear of every volume). Additive. |
| 128 | GSSimFxSweep (the ages of a game's blood splatters and effects, and which weather volumes a viewer is near). Additive. |
| 129 | GSSimInputWire (a command written, rounded through the wire and copied by its layout). Additive. |
| 130 | GSSimNetClock (a client's net clock). Additive. |
| 131 | GSSimBulletFlight API 2: `wind` (the air drag works against) and `rewound` (where lag compensation may put a body, so a bullet with lag flies here too); GSSimUnlagRing.swept fills it; GSSimTracers.add_sized (a bullet's own width and length). Additive: begin, aim, fly and add take what they took. |
| 132 | GSSimSnowBake and GSSimWindLoop (GameSpice Weather's snow and wind bakes). Additive. |
| 133 | GSSimSurfPilot (a surf bot's whole pilot tick: forecast, veto and what they simulate), GSSimSpawnSight.draw_clear (a whole scatter pick over the sight rays), GSSimRosterGuns.behind (whose motor row a shot cannot go by), GSSimWorld.write_back (what a turn moved, into the script arsenals), GSSimBodyTurns.hold and still (whether any target moved since it was looked at), GSSimRosterReads.bodies_sided (map bodies with their sides); GSSimRosterReads.hulls gives a crouched player's height. Additive. |
| 134 | GSSimCourseTick (what a course does to its players after their move, their figures and resting weapons). Additive. |
| 135 | GSSimRosterLanes (a game's whole player loop over GSSimRosterTick.walk_row). Additive. |
| 136 | GSSimHordeBodies (Zombie Zone's whole body loop). Additive. |
| 137 | GSSimRoofMask (the roof height map that stops a weather's precipitation, baked natively). Additive. |
| 138 | GSSimWeather, GSSimSnowCover, GSSimWindSound, GSSimFxWeather (a weather's frame, its snow cover's build and its wind's playback, one call each). Additive. |
| 139 | GSSimCourseTick.rest_hands (the resting weapons' whole tick, written back), in place of 134's `hands`, which no tag had. |
| 140 | GSSimStompPairs (who a fall can have landed on), GSSimBotWalk.hop_and_duck and GSSimSightRay.clear_count. Additive. |
| 141 | GSSimBotThreat.pick (a bot's ranking and its sight rays in one call) and GSSimSpawnWatch.living (a spawner's living ids). Additive. |
| 142 | GSSimSever (which part of a body a killing hit takes off, once a death). Additive. |
| 143 | GSSimWipeoutAfter (what a Wipeout course does to every player after their move, one call). Additive. |
| 144 | GSSimDeathrunWalk (a stand-in activator's arrival time at every trap's button, its sight and floor rays with them). Additive. |
| 145 | GSSimHullRows API 2: `lagged` (a server's lag-compensated hulls in one call) and `viewed` (a client's), both at the crouch height the mover's view had. Additive. |
| 146 | GSSimPlaylot.pull_props (the server's prop pull) and set_liquids, splashes (a client's splash check). Additive. |
| 147 | GSSimMatchWeather (a match's weather: roll, wire snapshot, wind on the bullets and the client's view). Additive. |
| 148 | GSSimHungerBot (every Hungario bot's command for a tick in one call). Additive. |
| 149 | GSSimZzHands, GSSimZzBallistics, GSSimZzDisasters (Zombie Zone's per-tick grenade, bot, supply, bullet and disaster hooks). Additive. |
| 150 | `GSSimZzGait` (stand-in sprint and slide, one call a drive); `GSSimZzBallistics` takes the game in `resolve_shot` and lands flown bullets itself (`on_spawned`, `on_hit`, `on_expired`). Additive but for `resolve_shot`, which only Zombie Zone calls. |
| 151 | GSSimBarrelSmoke (the heat of every gun barrel drawn and the smoke off them) and `GSSimCarryState.set_kick` (how the gun in hand kicks the figure). Additive. |
| 152 | GSSimMotorBatch.stand_hulls and the row bit 128: a crouched walker's stand-up test sees hulls resting on their own. Additive. |
| 153 | GSSimMotorBatch.hull_above: the stand-up test against a list of hulls, for a tick run outside the batch. Additive. |
| 154 | GSSimShotCrowd (every watched shooter's flash, streak, impact and mark: one call a shot, one a frame). Additive. |
| 155 | `GSSimConcussion`; the round view reports knocks and rolling; the flight step's `blocked` callable may answer [point, normal] (a PackedVector3Array) as well as a bool. Additive. |
| 156 | `GSSimRosterGuns.finish_guarded` and `note_guarded` (the idle weapon turns of spawn-protected players, and their protection record), `GSSimHullWorld.sides_from` (every slot's side from a scoreboard's records). Additive. |
| 157 | `GSSimZzBallistics` writes and hears the flown bullets on the wire (and the weather and disaster parts, `serve_world`, `hear_world`) and does a shot's toys and marks itself (`shoot_toys`, `push_toy`, `crate_shoot`, `collect_marks`, `mark_shot`); it no longer calls the game's `_shoot_toys` or `_mark_shot`. Additive but for that, which only Zombie Zone relies on. |
| 158 | GSSimRunBook (a tick of every player's timed run in one call), GSSimRunRows (a game's players read into its rows), GSSimRunFeed (one player's replay recorder) and GSSimRunTape (a replay's frames). Additive. |
| 159 | `GSSimBotTable.set_sprint`: the button a calm moving bot holds, for a game whose plain run is slower than its sprint. Additive. |
| 160 | GSSimVehicleFleet (a spawner's tick: every stock vehicle's command and drive in one call), GSSimVehiclePads (the look at the spawn pads) and GSSimVehicleWreckClock (a crash's clock and smoke). Additive. |
| 161 | `GSSimSeeker` (a launcher's lock-on, directional mine triggers) and `GSSimFlights.set_homing` (guided and top-attack projectiles). Additive. |
| 162 | The motor's `wall_run_requires_sprint` (bit 1 of the `wall_run_requires_forward` tunable column; a run then starts only with sprint held in jumped air), and `GSSimBotTable` keeps a crouching runner's sprint held, so it slides. Behaviour, no new calls. |
| 163 | `GSSimFigureSteps.frame_crowd` and `crowd`: every armed figure a batch owes a step is gathered, stepped and written back in one call; only the figures that need script are answered. Additive. |
| 164 | `GSSimKillcamPoses.draw`: a replayed kill view frame's bodies placed, posed and stood on the floor in one call; the bodies that need script are answered. Additive. |
| 165 | `GSSimSeeker.trips_table`: directional mine triggers read off the resident player table, owner and own side left out. Additive. |
| 166 | `GSSimRosterTick.PUSHES_DIRTY`: `begin_rows` and `walk_row` tick a player whose state a script write changed since his last tick (a client's own player, rounded to the wire's floats after every tick), instead of leaving him to the script. Additive. |
| 167 | GSSimTrailerRoll (a trailer's drag, brakes and grip, as its child) and GSSimBridgeDecks (a route's plank bridges: loads, sag, failure and what to send), for Dangerous Delivery. Additive. |
| 168 | GSSimNpcTurns (the NPCs whose turn it is to look this tick), for gs-npc. Additive. |
| 169 | `GSSimFigureSteps.frame_ease`: an armed figure easing out of a clip cut (`GSHumanoidBlend`) stays on the whole native step, `crowd` included. Additive. |
| 170 | `GSSimFlights` mine and seeker rows (`add_spawn`, `mine_kind`, `seeker_kind`, `set_trip_state`, `hold`; armed mines trip in `tick`) and `flare` (an illumination round's falling light); `GSSimShotCrowd.petals` (muzzle flash petal placement). Additive. |
| 171 | `GSSimOwnPull.pull`: a predicting client's own player pulled whole in one call (movement with its hold, weapon fields, exact copy, rest); 0 leaves it to the script, 2 leaves only `net_fitted`. Additive. |
| 172 | `GSSimRagdollYard`: every falling and lying ragdoll of one `GSPlayerRagdolls` ticked, faded and drawn in one loop; a body goes back to its script for an event tick, a face plant, a topple or an overridden hook. Additive. |
| 173 | `GSSimMapPulses` (a map's hurt and regen volumes over the whole roster, one pulse per interval); `GSSimDeadlines.wait` and `advance` (waits in seconds on the class's own clock). Additive. |
| 174 | `GSSimRoomRays.step`: a room step's rays, sweep, easing, tail class and effects in one call, on the enclosure's own properties. `GSSimAudioSteps.ground_names` (called once: `steps_tick` then answers `[key, loudness, surface]`) and `slide_voices` (called once: `slide_step` then shapes and carries the running loops). Additive. |
| 175 | `GSSimFalls` API 2: `note_all`, `set_stomps` and `land` (a tick's falls and who landed on whose head in one call each) and `GSSimUnlagRing.record_all` (the rewind ring's whole tick); a player whose row is out of date is read in Rust. Additive. |
| 176 | `GSSimMapPlaces`: a map's volumes (`GSSimMotorBatch.set_places`' rows) on one player outside a batch, a client's own or one ticked alone; says a fall out of the map even inside a teleport. Additive. |
| 177 | `GSSimNavRoute.avoid` and `route_for`: ground one side of the bodies keeps off, with every other side's paths as before. GSSimBotMind reads "short" in a route answer (it stands at the road's end instead of walking on to the goal) and tells it as event 1024. Additive. |
| 178 | `GSSimNavBuild.adjacency` and `label`, `GSSimNavSearch.pieces`: a navigation graph's adjacency, strongly connected pieces with their reach table, and two-way pieces in one call each. Additive. |
| 179 | `GSSimKnifeTrail.fly` (a thrown knife's whole frame: camera, ribbon, glint, model) and `GSSimHurtSway` (the held gun's sway after a hit). Additive. |
| 180 | `GSSimNameTags` (`name_tags`): every remote body's name and health tag, read, judged, faded and placed in one call a frame. Additive. |
| 181 | `GSSimRosterReads.map_bodies`: the map world's bodies with their sides, from the roster in one call a tick; it keeps each player's Dictionary. Additive. |
| 182 | `GSSimKillcamPoses.draw` puts the hands of a pose recorded with a hand off its gun back on it (`GSHumanoidFigure._solve_unheld`) instead of leaving the body to the script. Additive. |
| 183 | `GSSimVehicleMatch` (setup, ride, crew, seat, shoot, water_surface, watch_sky, strays): a vehicle match's server tick in whole passes. `GSSimMapPlaces.ladder_touched`: whether a hull touches the ladder of a written tail. Additive. |
| 184 | `GSSimViewFollow` (setup, frame, fit, size, depth, bounds, fingers, hands): a player's own arms on the drawn weapon, one call a frame, tuned by a script's static vars. `GSSimViewArmsGuard` (drawable, guard, set_plain, reset): whether they draw, and their plain material copies. Additive. |
| 185 | `GSSimOwnPull.setup`, `gate`, `run`, `taken`: the predicting player's net pull with its own checks (authority, overrides, switches), hold widths, wire table and fitting code, in one call. Additive. |
| 186 | `GSSimLegs.set_stand` (a standing figure's feet stay put, then step to the pose) and a knee that stays in front when the leg is nearly straight. Additive. |
| 187 | `GSSimFigurePose.arm_base`: a carrying arm is solved from a fixed reference pose, so its roll does not flip. Additive. |
| 188 | `GSSimTraverse.step` (a figure's swim and ladder pose with the held item stowed on the back, in one call a step). Additive. |
| 189 | GSSimNavEdit: manual navigation edits replayed by position, the connectivity check, and the nav editor's window, pick and line mesh. Additive. |
| 190 | `GSSimNavBuild.link_pairs`: one-way link tables as the from/to pairs `label` takes, in one call. Additive. |
| 191 | A shooter command's row (`GSSimInputBatch.push_command`, `encode_command`, `GSSimInputWire`'s `by_row`) may end with the bits its weapon index takes, 8 without it (was a fixed 6, which garbled Fatal Contact's firing commands); `GSSimKnifeTrail.fly` draws a `top_level` trail. |
| 192 | `GSSimRosterReads.map_bodies` takes `swapped`: a Day of Defeat map's numbers, red 3 and blue 2. Additive. |
| 193 | `GSSimMatchAir`: the per-tick weather clock of a game that rolls its own skies (age, gusting wind written to the bullets, snow depth, timed reroll, disaster nodes' step), and `GSSimMatchAirView`, which drives the weather node, wind sound and disaster camera shake each frame. Additive. |
| 194 | `GSSimCarryWords` (`words`, `holds`, `apply`): a gs-weapon arsenal against the net carry words; `GSSimViewArms.hand_kind`. Additive. |
| 195 | `GSSimSecondary.shape`: the upper body's shape for one figure (hip twist, sway and roll, strafe hips and lean, head held on aim, chest steadied, overlap, per-figure variation); all off until called. `state()` gains a tenth value. Additive but for the ragdoll yard's limb spin ceiling: 10 rad/s (was 14), and 18 in the first 0.4 s (was unheld). |
| 196 | `GSSimAudioDesk` (`GSAudioManager._start` and the stock sink's start path in one call: `attach`, `start`, `drop_streams`, `take_spent_usec`), `GSSimAudioSteps.steps_run` (a footstep tick that plays its own steps, landings, gear and splashes), `GSSimShotPlayer` (`GSShotPlayer` in one call a shot: `bind`, `add_shot`, `plan`, `fire`, `advance`, `queued`, `tail_voices`), `GSSimShotCrowd.set_impacts` (its landed shots play their own sound; `shot` takes four more numbers) and the crowd placing its riding pieces itself (`place_behind`); `GSSimFiredQueue` (Fatal Contact's queue of other players' shots: `configure`, `flush`, `stale`, `forget`). Additive. |
| 197 | `GSSimMove.apply`: a figure's dash, launch and wall jump pose (hips, chest, head, legs and free arms), in one call per figure per step. Additive. |
| 198 | `GSSimFlights.set_bodies`: rigid bodies (vehicles, props) stop flights over a script world ray. Additive. |
| 199 | `GSSimKnives` (`tick`, `mirror_tick`, `draw`, `path_point`): gs-weapon's thrown knives, the whole server tick, the client's mirrors and the frame in one call each; the layer's script hears only events. Additive. |
| 200 | `GSSimBotMind.set_wall` and think option 8192: a batched think probes for a wall to run along and puts a stuck bot's hop, side-step and nudge on the intent itself (act value 13 then has bit 40), so only a stranded one is told; `row_settle` value 7 gains 4. `row_settle_into(brain)` writes all a settle has (`row_settle`, `row_marks`, `row_road`, `row_waypoint`, the unstick) onto the GSBotBrain and its parts by itself. Additive. |
| 201 | `GSSimLayerWatch` (`layer_watch`): whether any layer, flag or tree group a server follows changed since the last tick, in one call. `GSSimNetUnsent.scripted` (an interpolator with a `newest_tick` of its own is asked itself), and `step` shows and hides the hidden players when a replay starts or ends. `GSSimNetPullRoster.pull` sends a kept player's parachute (`net_chute`). Additive. |
| 202 | `GSSimOwnTick` (`setup`, `predict`, `rewound`, `simulate`, `pre`, `body`, `apply_movement`, `covered`, `settle`, `note_switch`, `tail`): the predicted player's whole tick, from movement to the post tail, and `GSSimWeaponRollback`, what its weapons held at each predicted tick; `GSSimPacer` (`note_tick`, `pace`, `window`, `reset_window`, `sleep_line`): a sim host's whole frame wait. No script twins. Additive. |
| 203 | `GSSimNavRoute.way_from` (`route_for` for a body anywhere: it begins at the nearest point of the mesh) and `joined` (whether a point can be walked to from another, rides too, without a search). `path`, `route` and `route_for` search on past 4096 polygons for a goal that can be walked to instead of ending short of it. Additive. |
| 204 | `GSSimNetPullRoster.pull` pulls every net with stock hooks whole: its first pull, a new owner, arsenal or wire width, the exact copy and the carry mask too. `whole()` says the library does. `own_copies` answers true and `owners` nobody, for games built before. Additive. |
| 205 | `GSSimBullets`: gs-weapon's simulated bullets with their rows and whole tick here (`spawn`, `step`, `aim`, `fly_one`, columns); `GSSimBulletFlight` stays for gs-weapon before API 104. `GSSimWorld.raise_events` emits what a turn did on the arsenals' own signals, and `write_back` asks its table's `_rebuild` for a moved weapon and writes the rest itself. `GSSimDropClock.positions_of` gives lying drops' places as one array. Additive. |
| 206 | `GSSimZzMotorTurns` (`turns`, `deciding`): which of Zombie Zone's stand-ins run their motor and which decide this tick, one call each for the team; `GSSimZzBodies` (`advance`): a tick of the survivors' bodies (bleeding, temporary health, limp, statuses, slows, protection, the way back, the footing net), which answers with deaths, rescues and moves only; `GSSimZzWalkers` (`push_survivors`, `push_zombies`, `any_fast`, `survivor_victims`, `zombie_victims`, `note_moved`, `take_moved`): its walkers against the loose toys and crates; `GSSimZzMirrors` (`hide_unheard`): a client's zombies the server no longer tells about; `GSSimZzSight` (`look`): every stand-in's look at the crowd (kept answers, ranking, sight rays, memory), one call a tick; `GSSimZzLine` (`friend_in_way`): whether a friend stands in a stand-in's line of fire, hitboxes and sight lines past the target included; `GSSimZombieBrains.feed_survivors` and `feed_barricades`: the horde's own tables, read here; `GSSimZzTeam`: what Zombie Zone's round asks of its team (`on_side`, `standing`, `all_in`, `left_start`, `anybody_near`, `points`, `anybody_in`, `opener`, `nearest_dead`, `aimed_at`, `nearest_hazard`), one call each; `GSSimZzCarryWatch` (`moved`, `due`): whether its carry rules moved and whose load to weigh again. Additive. |
| 207 | `GSSimZzOnlookers` (`charges`, `beams`, `in_a_box`, `to_mend`): what Zombie Zone's client draws and hears of the others each frame, one call each; `GSSimZzMirrors.pull_toys`: every map toy's place into its net fields. Additive. |
| 208 | `GSSimAmbience` (`mood_step`, `bed_step`): a frame of gs-audio's `GSAmbience` and `GSAudioAmbience`, level, fades, voices and timers, which calls the script only when a mood, a bed or a one-shot is due. Additive. |
| 209 | `GSSimMapVolumes` (`set_nodes`, `set_scapes`, `touch`, `hear`): a tick of gs-map's trigger volumes, brush test included, and of its soundscapes, which calls the script only for a volume somebody is in and a soundscape that changed; `GSSimTouchDoors` (`add_door`, `step`): a tick of its touch doors. Additive. |
| 210 | `GSSimMapMovers` (`set_movers`, `push`, `view`, `show`): a tick of gs-map's doors, lifts, spinners and trains, which carries and pushes bodies and places the models, and calls the script only for a body it moves, one that blocks it and an entity with its own view. Additive. |
| 211 | `GSSimCameraProbe` (`place`, `resolve`, `reset`, `state`, `clear_length`, `is_inside`): a frame of gs-core's `GSCameraProbe` and `GSCameraBoom`, sweeps and children included; `GSSimCameraFade` (`update`, `analytic`, `release`, `count`, `amount`): a frame of its `GSCameraFade`. A script `resolve` or `_analytic` a game overrides is called. Additive. |
| 212 | `GSSimPropField` (a map's physics props and exploding barrels: people, shots, blasts, fuses, wind, the wire and the client's copies); `GSSimTraceMirror.add_mover` and `remove_mover` (rigid bodies in the mirror, posed again only when they moved; a sleeping one is looked at when it emits `sleeping_state_changed`). Additive. |
| 213 | `GSSimPropField.walkers` and `crowd`: Zombie Zone's players and zombies around its physics props, read in one call each; a zombie a prop holds up tears at it and shoves it, and its body's `prop_barred` says where. `GSSimZzBallistics` hands a flown bullet to the prop it hits, and a prop wears no bullet mark. `GSSimSightRay.reached`: which of many people a blast has a clear line to. Additive. |
| 214 | `GSSimFigurePose.carry_style` takes a seventh value, the degrees a shot rocks the chest (`GSHumanoidCarry.body_kick`), said by `carry_kicks_body`; a swap takes the gun down in 0.19 s. Additive. |
| 215 | `GSSimFigurePose.carry_reload(kind)`: a reload choreographed by the kind of gun (magazine, shells, belt box, tube), with the support hand and the gun itself moving; 0 keeps the old path. |
| 216 | `GSSimWallRun` (`apply`, `lean`, `hips`, `sole`, `reach`): a figure's wall run pose in one call: hips carried to where the legs reach the wall, the body leaning on it under any roll of its own, soles turned to it, a free wall-side hand on it, the arms riding the chest and the support hand's grip handed back as it moved with them. Additive. |
| 217 | `GSSimWeaponPose.set_sight_eye`: an aimed eyepiece close to the eye moves less with the walk. The view bob is counted on the footstep stride (a dip per footfall) in Rust; the pose tunables bob_per_metre and bob_max_rate are no longer read. Additive. |
| 218 | `GSSimTraverse.sling` (the held item on the back with the body left to its clip, for an emote) and `GSSimFigureMind.flags` bit 19 (slung: the hands neither carry nor hold the gun). Additive. |
| 219 | `GSSimCarryState.bashed(seconds)`: a gun bash on the carry (gun and both hands driven forward, chest leaning in). Additive. |
| 220 | `GSSimWeaponPose.reticle_offset`: how far off the command's aim a scoped or optic reticle points, so the shot goes where the reticle is. Additive. |
| 221 | `GSSimInputBatch.takes_reticle`: `push_command` and `encode_command` take a row with a reticle offset, and a firing command carries it (a flag bit, then two -3 to 3 degree fields when not zero). The old row is written as before. Additive. |
| 222 | `GSSimReticle`, a child of a scope overlay: each drawn frame it writes the view model's `reticle_ray` and turns the lens camera down it. Additive. |
| 223 | Arsenal rule `reload_dry_magazine` (an empty one-shot or tube weapon reloads on a dry pull); `GSSimRosterBots` holds a charge weapon to full charge then lets go, and a bot keeps launchers off point blank. |
| 224 | `GSSimTurnLimit.set_accel`: while the body is off the floor, and for `land_time` seconds after, `GSSimLegs.lower` has the legs follow their pose with a bounded acceleration instead of a rate cap (a second, higher bound for a held leg of a slow body; a falling leg kept out of the floor it lands on; a body raised, eased, by as much as a followed leg is drawn under the floor), so a landing no longer snaps a knee. Off until called. Additive. |
| 225 | `GSSimFigurePose.carry_style` reads an eighth value, the grip's pitch cap in degrees (`carry_caps_grip` says so): the grip follows the look only that far up while the gun's turn follows all of it. Additive; 0 is the old carry. |
| 226 | `GSSimShotAim` (measure, aim, sanitise, apply, apply_net) and `GSSimInputBatch.push_aimed` / `encode_aimed`: an aimed shot follows `fire.reticle` with no script glue; a by-row command's `fire:reticle` is read off its fire. Additive. |
| 227 | `GSSimPropField.crowd` writes a body's bool `at_prop` in place of `prop_barred`, and `GSSimHordeBodies.begin` poses each body a prop holds up whose brain is `bashing`: stood, `anim` attack, turned to the prop. A push, wind or blast on a prop the engine has not stepped yet waits for that step instead of launching it as if it weighed 1 kg. `prop_barred` is gone; only Zombie Zone's unreleased `map-physics` branch read it. |
| 228 | `GSSimFigureStrike`: a knife slash and stab, a punch, a knife throw and a grenade throw posed on a figure (both arms and the chest), stepped in Rust. Additive. |
| 229 | `GSSimSkyLight` (`set_time`, `set_weather`, `bind_level`, `refresh`): the level's sun, ambient light, sky and lightmaps eased for the weather, the hour and the light level, and put back exactly. `GSSimMatchWeather` (its `API` is 2): `sv_time_of_day`, `sv_time_cycle_sec` and `sv_light_level` are declared like its other settings and go out in the snapshot (ten numbers, was seven: both ends need this level); `set_climate` says what `sv_weather map` picks by. |
| 230 | `GSSimZoneWeather` (`configure`, `follow`, `document`; `GSSim.has(&"zone_weather")`): the sky over one point of a world that draws its weather per zone along routes, handed to a `GSWeather` when it changes. |
| 231 | `GSSimSecondary.head_snap`: each `hit` also snaps the head and neck back by these degrees; nothing below the neck moves. 0 (the start) is off. `GSSimSkinMesh.bake_capped`: `bake` with each cut of the taken triangles lidded, the lid an extra part with surface -1. |
| 232 | `GSSimPropField.crowd` lets go of a body (`at_prop` false) after 120 seconds at props it cannot get past, until it has been away from them for a while, so a game's own stuck rescue can wait on `at_prop` without waiting for ever. |
| 233 | `GSSimSecondary.apply`: a sideways pelvis sway is rolled back at the waist (waist and chest counter-bend), so the shoulders and head stay where they were; a game may then draw the sway against per-bone hit zones. |
| 234 | `GSSimRoadConditions` (`configure`, `step`, `gust`; `GSSim.has(&"road_conditions")`): the sky, ice, gravel, bridge load and side wind on one truck in one call a tick. `GSSimStrikeBolts` (`configure`, `step`, `count`, `column`; `GSSim.has(&"strike_bolts")`): a client's lightning bolts in one call a frame. |
| 235 | `GSSimFigureMind.gait` (start acceleration, brake, least sprint speed): a hard start goes straight into the run or sprint, a stop from a sprint goes to the walk without flashing the run, and a held sprint key is no sprint at a walk. All 0 (the start) is the old rule. |
| 236 | `GSSimTurnLimit.set_even(window, window_speed, floor_accel)`: the legs `set_accel` follows are the mean of their poses over a short window, on the floor too, so a planted foot stands where the rate cap dragged it; there, once a landing is over, they turn with `floor_accel`, as a leg too slow for a stride swings past its plant and drags. A held foot the smoothing left over the floor is drawn down to it. `GSSimLegs.set_step(clearance, keep)`: a standing foot is held on as the body strides off and stops, and a travelling foot clears the floor. Both off until called. Additive. |
| 237 | `GSSimLegs.ankle_deg` and `GSSimTraverse.ankle_deg` (42 by default, 0 = off): how far a shoe turns off its shin on a wall, in the air, in a swim and on a ladder. `lower` also keeps the shins on their feet on a wall. |
| 238 | `GSSimFigureStrike.BASH` (a gun bash: the body only, the hands stay with the gun) and `body` (0 poses arms and chest only): every stroke now shifts the pelvis over planted feet and counter-turns the head. |
| 239 | `GSSimMapVolumes.touch` tests a body as its box (`radius` in its record, 0.4 m without one), no longer as the line up its middle: a trigger in front of a shut door catches who stands against the door. `GSSimMapVolumes.touches(node, info)`: the same test for one body and one volume, for a check. |
| 241 | `GSSimSecondary.breath_lift(deg)`: a breath in lifts both shoulders of a figure that stands still, on a fuller in-out-rest curve. `GSSimSecondary.shrug_brace(deg, wait, hold)`: a hit's shrug becomes a held brace after the flinch. 0 degrees of either = off, the start. (240 is `GSSimFigurePose.carry_raises_look`.) |
| 242 | `GSSimWipeoutMachines`, `GSSimWipeoutWatch`, `GSSimWipeoutHands`, `GSSimWipeoutAfter`, `GSSimWipeoutRunners` (`made_by`, `drawn_from`, `tune`, `course`, `run`, `aim_once`, `race_order`): a tick of mg-wipeout's machinery, of what its course does to everybody on it, of what follows the tick and of every stand-in's command, each one call for all players. `GSSimWipeoutView` (`stamp`, `gun`, `eye`, `spin`, `crowd`): what its client draws each frame. `GSSimSeatWire` (`setup`, `commands`, `pull_all`, `pull`, `applied`, `interpolated`, `pull_bodies`): the replicated half of the seated players of any game, by tables. `GSSimPropMinds` (`made_by`, `tune`, `drive`, `reset`, `forget`, `mind`, `tests`): Prop Hunt's stand-ins. `GSSimRoundFrame` draws every player of a round game in one call a frame: figure, beacon, flashlight, and the killcam record and replay. `GSSimMurderMinds` drives the murder-mystery stand-ins. `GSSimMurderTick` (module `murder_tick`), `GSSimDoorState.pose`, `GSSimUnlagRing.record_seated` and `GSSimMurderMinds.send`. `GSSimPropTick` (`toys`, `taunts`, `reveals`, `beacons`, `left`, `fallen`): prop-hunt's tick over everybody. `GSSimCopterMinds` runs mg-smash-copter's stand-ins (`made_by`, `ground`, `drive`, `aim_of`, `forget`); `GSSimCopter.living` and `stick` are gone. `GSSimDecks.load_all`, `step_all`, `clear_loads`, `add_one` and `pull` work on the script's deck objects and replace `loads`, `step` and `bots`: take mg-smash-copter's matching version with this level. `GSSimHunger` gains `hunted`, `bites`, `landings`, `hazards` and the whole-world tick calls and loses `hunter_contacts`; `GSSimHungerLevel` gains `keep_clear` and `draw_scatter`, loses `pressures`; new `GSSimHungerCanvas`. `GSSimDeliveryTick` and `GSSimTankSlosh` are mg-dangerous-delivery's tick. `GSSimDeliveryDrive` is the delivery trucks' engine and box. `GSSimDeliveryHazards` is new. `GSSimKillViewEyes`, `GSSimKillcamRing` and `GSSimKillcamStage` run GameSpice Replay's kill view and killcam, and `GSSimPickupReach.gather` reads GameSpice Loadout's pickups. `GSSimDirectorStress` (API 3) holds the director's players itself (`join`, `leave`, `report_one`, `note`, `advance_skill`, `multiplier`, `skilled_total`), and `GSSimNpcDirector` gained `choose`, `sees`, `idle` and `left_behind`. The rest is additive. `GSSimSpectateHistory` (`record_from`, `record`, `sample`, `set_capacity`): the delayed spectators' ring.; `GSSimEffects`, `GSSimHazardPool` |
| 243 | `GSSimRounds` (`setup`, `step`, `add`, `clear`, `count`): every rocket and grenade a client draws, in one call a frame over the `GSSimFlights` rows; its signals `fresh`, `knocked` and `parked` tell the script of a new round, a knock and a node that is done with. Additive. |
| 244 | `GSSimOwnTick.setup` takes the weapon-name lookup and `GSSimOwnTick.note_lane` is new: a quiet turn's switch note and weapon lane in one call. The own tick also settles a fired weapon in hand and picks its weapon lane itself, and a player with script hooks runs `tick_post_head` by name. Breaking for `setup`'s callers (Fatal Contact only). |
| 245 | `GSSimRosterWalk.rules`, `tell` and `lanes`: the weapon rows, commands, guards and walk gates of a roster that changed since the last tick are read from the players and written to `GSSimPlayerState` in one call, and every weapon lane is handed out in another. `spans` marks the settled and quiet rows whose turns may be taken in runs. The own tick asks a player's row for its lane without a script call. `gather`, `again` and `asked` stay for a game that writes its gates itself. |
| 246 | `GSSimFcCrowd` (`setup`, `open`, `is_open`, `present_body`, `present_all`, `present`, `close`): Fatal Contact's frame of every drawn body. It thins the crowd, presents the viewer's own view and body, turns the remote ones, and at the close runs the guns, anim gates, clips and tails, calling a body's script only for work of its own. Additive. |
| 247 | `GSSimLocalEye` (`frame`, `land`, `forget`, `offset`, `drawn_position`): a frame of the eye a client looks out of, the drawn state with the view and correction laid over it, the stair step held back and the landing told when the eye is down, in one call. Additive. `GSSimFlagView.refresh` replaces its `track`, `forget`, `step`, `grip` and `first`. `GSSimKillLens.clear` returns nothing and steps out of walls itself, `settle` is gone, `clear_eye` is new. `GSSimFcArms` and `GSSimFcKillScreen` draw Fatal Contact's first-person arms and kill view; `GSSimFcOwnView` shows the own body. |
| 248 | `GSSimFcRewind` (`setup`, `rewind`, `restore`, `rows`, `confirm_traded`): Fatal Contact's lag compensation of a shot. It replaces `GSSimUnlagShown`, which is gone. Breaking for Fatal Contact only. |
| 249 | `GSSimFcShots`: the bookkeeping of Fatal Contact's shots in `GSSimWorld`. `GSSimFcShotTurn.run` reads it from `rust` on the game's shots and no longer calls `take` on the script. `GSSimShotProof` is gone. Breaking for Fatal Contact only. |
| 250 | `GSSimFcPosts`: the end of Fatal Contact's weapon turns: the idle players' queue for the posture call, their rigs' idle step (`GSSimRigIdle.run`'s, inside the same loop), and what each outcome does to its player. A class that overrides `_post_outcome` or `_note_protected_action` below `fc_game_idle.gd` is still called. |
| 251 | `GSSimFcGunTurns`: Fatal Contact's own steps around `GSSimWorld.turns`: states a script wrote, turns left to script, the weapon a client fired, health healed twice, the rigs' clocks, and the end of every turn with a used weapon. |
| 252 | `GSSimShotRows`: a tick's settled shots raised on GameSpice Combat's own shots, health and signals (`gs_combat_native_world.gd`): `send_rounds`, `run`, `run_span`, `raise`, `clear`, `reset`. |
| 253 | `GSSimRosterBots`: `push` returns nothing and leaves no row to script: `set_surf` takes `own`, and `set_shares`, `gun_for`, `recoil` are new. `push`'s arguments changed, so a caller of the older form needs the older level. |
| 254 | `GSSimRosterBots`: `thinkers` and `thought`, the loops either side of GameSpice Bot's `GSBotThinkAll.run_rows` (`fc_bot_think_all.gd`). |
| 255 | `GSSimInputBatch.push_own`, `encode_own` and `GSSimFcNetInput.sanitise`: Fatal Contact's command object read, packed and bounded without a script call; `GSSimInputWire` and gs-net's server tick use the same readers. |
| 256 | `GSSimKillViewBatch.take` writes the rows it records from; `settle`, `write`, `record`, `record_told` and `due` are gone. |
| 257 | `GSSimFcTouch.crosshair_kind` and `assist_targets`: what Fatal Contact's touch controls ask every frame. |
| 258 | `GSSimTps`: GameSpice Player Controller's third-person tick, look and camera rig frame. |
| 259 | `GSSimSampler`: GameSpice Player Controller's first-person, touch and third-person device samplers. |
| 260 | `GSSimSurfRide.steer`: a tick of gs-bot's surf ride (its end, the recorded row, the legs). |
| 261 | `GSSimNetPlayerWork`: a character behaviour's net input and tick bodies in Rust, named to gs-net by `net_work` and taken up with `use_net_work`. `input_by` and `step_by` hand a half to a game's own native (`GSSimPlaylotPlayerWork`, `GSSimAirdriftPlayerWork`, `GSSimHungryPieceWork`, `GSSimFcPlayerTick`, or a match net of `GSSim*Net`), and `apply_input_at` carries the tick. Additive. |
| 262 | `GSSimWorldReload` (`world_reload`): the third-person reload of each gun, played from the first-person reload sequence in one `step` a frame; `GSSimWorldAwake.set_reload_hand` leaves a slot's hand to it. `GSSimNetPullRoster` writes a net object's `net_aiming` from `player.aiming` where it declares one. Additive. `GSSimFlights.set_combat`, `set_passing`, `stuck_to`, `stuck_offset`, `cell` and `flat_world`: projectile sweeps, touches and bounces. `GSSimFcOwnCommand.fill`: the own command. `GSSimFcGunOrders`, `GSSimRosterGuns.join_throwers`: the weapon turns ordered. `GSSimFcWholeTurn`: a refused turn finished. `GSSimSurfRide.steer_stock`, `.event_at`; `GSSimSurfLegs.steer` also begins and ends the rides. `GSSimFcMoveSpeed`: how fast each player may run. `GSSimSpawnSight.begin_flat`, `GSSimSpawnPick.occupy`. `GSSimFcFireKeys`: the client's keys as commands. `GSSimFcJailView`. `GSSimFcOfflineBots`. `GSSimFpsControllerTick` runs a first person controller's tick around its motor (and `GSFpsStats.observe`). `GSSimHullSweep.sweep`: the other players' hulls in one sweep of `GSFpsHullBody`. `GSSimMotorRows`: the rows of the script motor batch. `GSSimFpsDraw`: where a first person controller is drawn. `GSSimFpsVolumes`: who enters water or a ladder. `GSSimBodySeats`: gs-combat's seats, rigs, vitals and guests for the world; `GSSimShotRows` reads the boxes and hit groups from it. `GSSimFcRideWatch`: the surf rides players are on while the server records them. |
| 263 | `GSSimSpectate.due` answers a `Dictionary[String, int]`. |
| 264 | `GSSimFigurePose.carry_raises_look`: `carry_style` reads a ninth value, `look_raise`, how much of the aim stance a look off level brings (0 = none, as before). `GSSimCarryState.set_shot_raise`: how much of it a shot not down the sights brings (1 = all, as before). |
| 265 | `GSSimSuspicion.observe` answers a `Dictionary[String, Variant]`. |
| 266 | `GSSimFlashlightWalk.add` connects the walk to the frame itself. |
| 267 | `GSSimEffects.advance` runs a `GSEffectManager` tick and emits its signals itself. |
| 268 | | 268 | gs-fx: `GSSimFxLightPool.prewarm`/`GSSimFxMeshPool.prewarm` take the frames and settle themselves; `GSSimFxLightBudget.try_take` takes the log; `GSSimFxGoo.advance` takes its owner | |
| 269 | GSSimVehicleRunOver.step_for, GSSimVehiclePush.rig |
| 270 | GSSimAnimGraph.leaving |
| 271 | GSSimHitFlinch.drive_with, GSSimDeadlines.file/start/poll, GSSimNpcLodDials |
| 272 | GSSimSurfHooks.open/turn, GSSimBotSeat.tell_last; bot hook asks in Rust |
| 273 | GSSimCombatShots and the shot rows log `trace_shots` damages themselves, through the manager's `_log_damage` |
| 274 | GSSimObjectives own_of, define, check_rules, offer_touch and run_alone: what a game overrides and one objective ticked alone, for gs-objective. |
| 275 | GSSimSpawnWatch advance_watch, open_watch and judge_watch: the whole watch tick and its verdicts, for gs-spawn. |
| 276 | GSSimVoiceRouter.relay_packet, GSSimVoicePlayback.ensure_speaker and GSSimVoiceJitter.set_codec: the whole relay and speaker setup, for gs-voice. |
| 277 | GSSimNpcDirector.choose_for/allows/flow_overridden/scoring_overridden/sees_from/flow; GSSimDirectorStress.join_id/join_rows/forget/note_id, skill rules as the resource |
| 278 | GSSimWeaponUse.hitscan_use, advance_hitscan, ready_hitscan, shown_hitscan, class_of, drop_at; GSSimWeaponSeat.read_back; GSSimWeaponSpread.tuning_row takes no ballistics |
| 279 | The staged figure keeps a gun bash going with the gun in hand, and a traverse made there gets the figure's `ankle_deg`. |
| 280 | GSSimFigureSteps.tune_from reads the figure tuning statics off the script; GSSimOwnView drops its own cap and shadow copy (GSHumanoidOwnView._drop_cap and _drop_shadow are gone) |
| 281 | GSSimFigureTicks.replayed does a replayed pose's floor lift and foot plant (GSHumanoidFigure._on_a_floor and _lift_body are gone) |
| 282 | GSSimViewArms.wrist_targets and hand_error (GSPlayerViewArms' tool and test readings, its GDScript hand maths is gone) |
| 283 | GSSimOwnView.recolour and tell_cap, GSSimViewHand.curl_map |
| 284 | GSSimCarryWords.step_pose, GSSimRagdollPose.plan_parts |
| 285 | `GSSimHullView.rewind_view(owner, mover, bodies, tick, mover_feet)`, `count_miss(owner, missed)`, `ring_between(owner, key, older, newer, render)` |
| 286 | `GSSimFpsSettle` (`settle_surface`, `categorise`, `write_clocks`, `fill_hit`, `add_laps`, `batch_flags`), `GSSimFpsBody.send_pending`, `send_flat_boxes` |
| 287 | `GSSimNetGlue`, `GSSimNetHistory.sample`, `GSSimNetServerTick.offer_said`/`offer_batch_said`/`acknowledge`, `GSSimSnapshotCodec.set_writer`: the send, clock and input bookkeeping of gs-net. |
| 288 | GSSimReplayGlue; replay taps tell_through; GSSimKillViewEyes.tick/sample; GSSimKillcamStage.record_frame (gs-replay) |
| 289 | gs-npc hot paths: senses update_target/asks/sees, steer step_brain/settle, limbs limb_at/points_of, prey rows_as, crowd count_near, nav line ready/leg_memo, navbuild apply_cover/begin_native/worker_count/bridge_pairs, search prepare |
| 290 | fc-weapons feed cover: GSSimFeedCover (lift, seat, lift_of, seat_of, opened) |
| 291 | `GSSimRigHooks`: a weapon rig's weapon-shown, sprint, class preset, stop-spin and phase bodies; `GSSimRigTurn` and the rig tick skip the stock sprint hooks |
| 292 | `GSSimWeaponViewHooks` (value_for, view_row, ocular_row, arm_trim, launch_waiting) and `GSSimWorldAwake.reload_fraction` |
| 293 | `GSSimMeteredPeer.hold_silent`: a server holds reliable messages for a frozen client and sends them when it is heard again |
| 294 | `GSSimFcFireKeys.read` measures the reticle offset (`GSSimShotAim`) as the script did |
| 295 | Fatal Contact's native command sanitise and late shots aim along the reticle (`GSSimShotAim`) |
| 296 | GSSimFcFigures: a shot, reload or switch ends an emote; a 0..360 replicated pitch is wrapped before it aims a figure |
| 297 | GSSimTraceNear.props_held: a physics prop the mirror holds as a mover no longer sends a player back to the space |
| 298 | GSSimFcNetInput.run aims the shot along the command's reticle, on the server and in prediction |
| 299 | GSSimFcOwnView.show_body shows the whole body in a vehicle chase view |
| 300 | GSSimFcVehicleDraw: own rider sets chase_view; seats with grips meta get hands; hands dropped on a seat without them |
| 301 | CTF flag markers built natively: GSSimFlagView draws the pole, cloth, icon, label and light, traces the floor and words the distance; GSSimFlagWarm warms one a part a frame |
| 302 | GSSimStallWatch.start(tree, limit_ms): logs any frame past the limit with where the time went, no profiler |
| 303 | GS2DMotor no longer has `_empty_command`: gs-sim builds the empty command (a motor that writes one is still asked) |
| 304 | `GSSimSecondary.arm_swing(deg, elbow)`: while a gun is held, a full stride swings the shoulders by `deg` and the elbows' pull fore and aft by `elbow` (1 = 45 degrees), on their own spring, so the arms run while the chest and the gun stay steady (0 and 0 = none, as before). `elbows_of(carry)` names the `GSSimCarryState` whose elbows swing; `GSSimSupportHand.elbows_of(carry)` the one whose swing `hold` adds to its pole. |
| 305 | zee-gs-weapons ports: `GSSimZeeView.view_row_for`, `GSSimZeeWarm.wanted`/`begin`, `GSSimShotEffects.retire_marks`. |
| 306 | Arsenal `holds_fire`: switching works while firing and reloading do not (GSSimWorld.set_holds_fire, the script-seated turn and the cooked grenade) |
| 307 | Red-hot barrels: `GSSimBarrelSmoke.bind_glow(view, world)`, drawn by `frame` |
| 308 | `GSSimMapBombs` (`add_target`, `goal`, `step`): bots plant and defuse at a Day of Defeat map's bomb targets, and which target wins a control point |
| 309 | Fatal Contact rules from main: the quick throw asks for the old weapon until it is in hand, your own body's new look-down step (no waist lean, legs never follow the look) |
| 310 | `GSSimAudioSteps`: snow underfoot (`GSAudioFootsteps.snow_depth`) sounds as `snow` and leaves pooled boot prints; gear rattles on landings and two running steps in five, never on a walk |
| 311 | Fatal Contact's remaining tick and frame functions in Rust (surf ride recorder and others): the pre-push efficiency gate's list. |
| 312 | `GSSimPuddles.set_level`: rain puddles in the open slow the motor to 0.9 and footsteps in them splash; same noise as gs-weather's puddle shader |
| 313 | `GSSimFcBotTick.refresh_world` sends a hill or control point objective through `FcControlPoints.aim` (bomb targets on Day of Defeat maps) |
| 314 | The stowed gun of an emote: `GSSimTraverse.sling_back` (metres behind the torso bone, read from the figure's `sling_back`), `GSSimTraverse.unsling` (in the hand at once), called when a shot ends an emote |
| 315 | `GSSimSnapshotHold.hold_after_gap`: a client that fell behind decodes only the newest tick of the backlog it polls |
| 316 | `GSSimPuddles.drift_to` and `level`: rain puddles fill in 90 s and dry in 240 s |
| 317 | `GSSimBotNavEdges.begin_lifts`: the ways up of a map's lifts, from the shaft's floor to the floor each side leads to at the top. The hops search looks closer round islands it left without a way out (windows) |
| 318 | `GSSimTurnLimit.set_even`'s legs land softer: the mean of their poses is weighted to its middle and grows with speed to .065 s at most, a foot still travelling is kept off the floor until it slows, a stance's foot stands where it stopped, a swing foot brakes early enough not to be thrown past its pose, and a foot held as the body strides off is let go once its clip swings it forward past the body, and a body whose foot would be drawn under the floor is carried up (at most .04 m). Legs lose a sprint's turn over a moment, not in the frame the body stops, and a striding body's swing foot too low to clear the floor lifts harder. A body that strides on the spot (a treadmill, a preview) keeps its legs' own pace. `GSSimTurnLimit.set_floor_speed(speed)`: the pace (m/s) from which `on_floor` legs turn at their full rate. |
| 319 | A living idle and a hit of its own: `GSSimSecondary.idle_life(amount, glance_deg)` (uneven weight shifts, breaths and looks aside), `GSSimSecondary.hit_jolt(deg)` (each hit throws the chest its own way, less within a burst), `GSSimSecondary.arm_rest(deg)` (empty hands hang nearer the body), `GSSimFigureMind.idle_rate(rate)` (how fast the idle clips play); each 0 is the old picture |
| 320 | `GSSimRoundClock`, `GSSimRoundModule` and `GSSimZzBoxRules`: the round games' phase clock, module tick and Zombie Zone box effects |
| 321 | GSSimTurnLimit.set_last_accel: bounds the turn of the drawn thighs, shins and shoes, and stops a knee at straight. When a frame is shorter than 40 ms and the body moves, the legs are planned over this frame and the two after it, so a foot starts down in time; a planted foot the bound would drag gets up to twice the bound. |
| 322 | `GSSimShotCrowd.fire`, `impact_at`, `marks_on` and `set_limits`: a whole weapon use (pellets, beam, rail, own flash) in one call, and the limits of a shot read off the shooter. `GSSimMotorRows.add`, `begin` and `starts` |
| 323 | `GSSimWorldAwake.frame`: the whole frame of the guns others hold, a launcher's carried round with it; a model is called only as its hand, magazine, arm or rest changes. Additive. |
| 324 | `GSSimAudioSteps.slide_pass` and `steps_pass` (with `slide_setup` and `steps_setup`): a slide, surf or footstep node's whole tick in one call; the script is called only for a loop that starts, changes surface or stops, and for the steps an override plays |
| 325 | `GSSimMotorClocks`: a script-run motor tick's view, clocks, cooldowns and stamina in one call. `GSSimAimSway`: aim sway and the held breath, a frame in one call. `GSSimGrenadePin`: the pulled pin. `GSSimSightMesh.own_sight`: a model's own notch, aperture or post in one call. `GSSimNetGlue.peer_due`. Additive |
| 326 | `GSSimVoteTick`: a vote director's and its clock's whole tick in one call (`advance`, `advance_clock`), whether a client's clock went stale (`stale`) and whether the open ballot changed (`ballot_moved`). Additive. |
| 327 | `GSSimSpectate.advance` and `client_step`: a tick of GameSpice Spectate's manager, and of a client's host, whole in one call; the script is called only for a viewer something happened to. Additive. |
| 328 | `GSSimVoteTick.timed_game` and `round_game`: a timed or round game's whole vote tick in one call; `poll` (the ballot feed), `eligible` and `view_stale`. The count of who may vote and "everybody voted" are taken natively. Additive. |
| 329 | `GSSimGameFrame`: the frames and ticks of GameSpice Game's own nodes (module, client, loadout server, hosted server, avatar actions, talk key, slide sounds) in one call each. `GSSimScreenFit`: the touch screen fit's poll. `GSSimNpcLodDials.follow`. Additive. |
| 330 | `GSSimWeaponTicks` (`drops`, `spawner`): GameSpice Weapon's drop layer and item spawner, a server tick each; `GSSimScopeLens.follow`: the scope overlay takes its look from the view model. |
| 331 | `GSSimZzTick` (`physics`, `simulate`, `tick_once`), `GSSimZzHordeTick` (`horde`) and `GSSimZzClientTick` (`physics`, `drive_view_rig`, `correct_view_rig`): Zombie Zone's server tick, horde tick and client physics tick, whole in one call each. Additive. |
| 332 | `GSSimViewModelFrame`: a held weapon's view model (fc-weapons `AwViewModel`), a render frame whole in one call, with its scope and zoom getters; `GSSimPoseFrame`: `AwWeaponPose` read and written in place; `GSSimScopeGlass`: the live lens in a scope's ocular. Additive. |
| 333 | `GSSimZzSmallTicks` (`killcam`, `grenades`, `boxes`, `sky`, `possession`, `step`): Zombie Zone's small server ticks and its killcam recorder, whole in one call each. `GSSimDeadlines.rows_due` and `keys_due` take typed collections too. Additive. |
| 334 | `GSSimZzSmallTicks` (`sample`, `replay`): a Zombie Zone survivor's own input and the killcam's replayed frame. `GSSimZzBoxRules` (`tick`, `reach`, `touch`): the stock boxes tick without their scripts; a handler that declares `on_tick`, `affect` or `height` again is still called. Additive. |
| 335 | `GSSimShotFrame` (`effects`, `layers`, `reload`, `props`) runs the shot effect, layered sound and reload nodes each frame. `GSSimFpsStyle` (`filter`, `preset`) applies a movement style to a command. `GSSimFpsDrive` (`local`, `drawn`, `command`, `walk`, `rest`) runs `GSFpsController` and `GSFpsRosterWalk` |
| 336 | `GSSimLookAtMeTick` (`step`, `doors`, `watch`, `rate`, `noise`, `pose`, `frame`): Look At Me's whole server tick, its doors, its witches' watch and its house for a frame. `GSSimWitchDraw` makes a witch with `_make_witch`, the scare view its figures with `_make_demon_figure` and `_make_clown`. |
| 337 | `GSSimNetClockFrame`, `GSSimNetFrame` and `GSSimNetPackets`: gs-net's clock, manager frame and packet path, whole calls. `GSSimServerFrame` (`server`, `console`, `stdin`, `events`, `rcon`): gs-server's nodes each frame. `GSSimTickStamps`: gs-profiler's tick stamps. `GSSimCameraProbe.boom` and `GSSimCameraFade.frame`: gs-core's camera nodes each frame. `GSSimFpsDrive.own_tick`: a tick by the controller's own begin, motor and end |
| 338 | `GSSimBotLists` (`hidden`, `clear_ended`, `sound`, `expire`, `drops`, `bodies`, `with_id`): the lists a `GSBotWorld` keeps in script, walked natively. |
| 339 | `GSSimBusPilot.drive_game`, `run_clocks`, `turn_knobs`, `set_own_choices`: a whole tick of the bus drivers and the stuck clocks, read from the game itself. |
| 340 | `GSSimFrameAverages` (`step`) and `GSSimFrameLog` (`add`, `charge`): gs-profiler's work on every measured frame, whole calls. |
| 341 | `GSSimBuses.set_shape`, `take_turns`, `break_under`, `clear_under`: a whole tick of what the buses drive into, calling `_bus_hit` for a hit. The player scripts' figure and beacon hooks are called `_build_figure`, `_make_marker` and `_on_beacon_boarded`. |
| 342 | `GSSimDeliveryTick.routes_stale`: whether the roads of Dangerous Delivery changed since the last tick, so the script tells them again only then |
| 343 | `GSSimDeliveryTick.follow_routes` reads each road of Dangerous Delivery itself (zones, wind, ice, gravel, checkpoints, boulder sites), only when one changed; it replaces `clear_routes`, `set_route` and `routes_stale`. Whether a boulder comes down is drawn here too, so the `boulder` row is `[what, road, site, lead]` and says it fell. |
| 344 | `GSSimDeliveryHazards.step`: a whole tick of the stage hazards of Dangerous Delivery, calling `_strike`, `_setup_sites` and `_warn` of the script that owns them. |
| 345 | `GSSimDeliveryDrive.gauge`: gear, rpm, redline, idle and whether it shifts, as one dictionary for the HUD and the sound. |
| 346 | `GSSimDeliveryTick.trips_due`: the drivers on a trip that somebody plays. `GSSimDeliveryStandIns.tune` reads the bot settings of the game itself and no longer calls `stand_in_skill`. |
| 347 | `GSSimNetLatency` (the packets `cl_latency_baseline` holds) and `GSSimNetTables` (what the tick and the snapshot ask of the registry, the settings and the per-peer budget of GameSpice Net). `GSSimNetFrame` settles the worker count itself; it no longer calls `_snapshot_workers`. |
| 348 | `GSSimDecks.step_field` / `load_field`: the platform field's decks and config are read in Rust. `GSSimRosterStep.run_props` / `run_crew`: the whole movement tick of Prop Hunt and Smash Copter in one call. |
| 349 | `GSSimNetTables.roll`; its lists (`all`, `predicted`, the simulated ones) and a peer's first record are made here, with no call back into the script |
| 350 | `GSSimHideBrain.tick` (the stand-ins' whole tick off the game), `GSSimHideRound.stomp_hits` and `judged`, `GSSimDoorState.pose_by` and `posed_at` |
| 351 | `GSSimNetInputs` (`GSNetInput.read_batch` and `write_batch` whole) and `GSSimNetReceive.ack_said` / `ack_payload`; every match port reads, acks, queues and writes an input packet here, with no call back into GameSpice Net but a command's own `_read` / `_write`. `GSSimFrameWatch` (the profiler's frame, its tree and GPU samples) and `GSSimVoteTick.ban` |
| 352 | `GSSimHideRound.step_rows`, `resolve_stomps`, `light_up`: Hide & Seek's walk, stomps and map lights, one call each a tick |
| 353 | `GSSimHideHead` (a skeleton modifier that shrinks one bone), `GSSimFcMapClock` (a client's map logic clock) and `GSSimFcRecoil.step`. Fatal Contact's shot trace, stance fit, breathing and prop sends run here; `GSSimFcTickVehicles.watch_sky` is gone, and `shot_fx_trace`, `fit_hitboxes_to_stance`, `after_step` and `tally_native` of its scripts are no longer called |
| 354 | `GSSimWipeoutAfter.step` and `keys`, `GSSimWipeoutRunners.tune_from`, `GSSimZones.first_at`: Wipeout's roster walk with its after-moves, the local player's keys, and the stand-ins' numbers, one call each |
| 355 | `GSSimDueWatch` (`watch`, `due`, `again`): whether what a game hands gs-sim now and then is due again, by the objects it holds and the tick |
| 356 | a ready bot is checked against its mind in Rust; the brain's sync methods run only where something changed or a game overrides them. |
| 357 | `GSSimMapIo.advance`: the clock of a map's logic, calling `GSMapIO._flush` only on a tick an event is due. Fatal Contact's client and server loops read the players, the tick, the sides, the eye height and the level mask here unless a class overrides them |
| 358 | `GSSimDeathrunDrive.begin_for`; `GSSimDeathrunTick.can_step`, `step_rows`; `GSSimTraps.lethal_at`, `reach_at`; `GSSimCoursePose.carry`: a deathrun walks and steers everybody without a script step in between |
| 359 | `GSSimSampler.handle_event`, `handle_touch_event`, `release_stuck_shift`: input events reach the samplers without a script step; `GSSimTps.apply`; `GSSimViewModelFrame.frame` |
| 360 | `GSSimSurfHooks.act`, `run`, `survives`, `advance_for_latency`: a surf pilot's turn and its simulated futures without a script loop |
| 361 | Deathrun: `GSSimDeathrunDraw` calls the player's `_on_held_changed` (was `_show_held`) when what the hand holds changed. |
| 362 | `GSSimZeeView.frame`, `belt_advance`, `belt_place`: the Zee view model's whole frame and its belt. `GSSimDisasters.director_step`, `director_frequency`: the disaster director's wait; it calls the director's `_arm` and `_strike_due(frequency)`. A Zee rig's sprint is told to the view here, without `_show_sprint` |
| 363 | `GSSimMurderMinds.run`, `died_in`, `sees_in`: the whole tick of the stand-ins from the script itself (survey, settings every so often, sight, doors, tallies); they call `_on_due` and `_on_lines`. `GSSimMurderGuns.draw`: the guns on the floor, building new ones through the client's `_build_gun` |
| 364 | `GSSimBodyTicks` (`body_ticks`): a player's body opens, closes and counts its tick without a script step, unless its class overrides the hook; `GSSimMotorRows.moved_after` |
| 365 | `GSSimObjectiveTick` (`objective_tick`): `advance`, `advance_flags`, `advance_ctf` and `run_alone` are `GSObjectiveManager`'s and `GSObjectiveCtf`'s whole tick, signals included; `GSSimFcObjectives` runs it without a script call |
| 366 | `GSSimHunger.heaviest`, `merging`, `stuck`: `leaders`, `mergers` and `wedged` as the monsters or pieces themselves; `interest_ids`: `interest` as an `Array[int]`. `GSSimHungerBot.rules`: the row `drive` and `fill` take, from the world's rules and the bots' profile |
| 367 | `GSSimHungerLevel.slots_blocked`: `blocked_many` for a field's own slots, their places and sizes read in Rust |
| 368 | `GSSimPropMinds.run(script, ray, every)`: the whole tick of Prop Hunt's stand-ins from the game itself (survey, settings, sight layers, tallies, old taunts); `thinking`: what one is up to as a dictionary. The script is asked by `_on_flee_asked`, `_on_heard` and `_on_shout_asked` |
| 369 | `GSSimToyBox`: the whole tick of gs-props' `GSPropBodyBox` (rests, losses, the awake cap) and its pushes and weights, scripts' overrides still asked; `GSSimToyTicker`: a node that turns a `GSSimToySwings` every physics tick. Games' ticks call both, and move the prop spawner's clock, without a script step |
| 370 | `GSSimPropTick.give_away(players, sides, side, live, left, late, few, remote)`: Prop Hunt's last props marked, from the round's numbers; `GSSimStandIns.picks(spots, at, near, kind, bad, snug)`: `pool` as scored copies of the places |
| 371 | `GSSimCourseTick.close` marks an admin-helped run itself and calls the player's `_on_admin_help` only when the state's modifiers change (was `_admin_help` every helped tick) |
| 372 | `GSSimShotFrame.voice(fx, stream, at, extra_db, falloff)`: one sound of a shot on a voice of its shooter, level, reach and pitch; `eject(fx, port, profile, speed_scale, size_scale, follow)`: a spent case out of the port, held or flying. Fewer script calls a shot |
| 373 | `GSSimKillcam` and `GSSimKillViewSolo`: GameSpice Replay's killcam clock, kill view frame and solo kill view tick, with no script step |
| 374 | `GSSimAirdriftCrew.pick_up(layer, near, delta)`: Airdrift's use keys and drops underfoot for everybody in one call; `GSSimCourseTick` compares the map's volume lists itself and asks the script's `_make_twin` only when one changes (was `ridden` every tick) |
| 375 | `GSSimSpawnClock`, `GSSimRoster.advance`: gs-spawn's protection and entity spawner clocks and gs-player's reconnect windows |
| 376 | playlot's soldiers are told of a new weapon through `_on_weapon_state` (was `_show_weapon_state`) |
| 377 | `GSSimVehicleFleet.run(spawner, delta)`: gs-vehicle's spawner tick; Fatal Contact's run-over and vehicle spawner take no script step |
| 378 | `GSSimPlaylotPlayers.walk(rows, game, players, seated, ids, own, tick, delta)`: playlot's whole player walk in one call; its beacon marker is asked for as `_make_beacon_marker`, a new hold as `_on_hold_changed` |
| 379 | `GSSimLitWorld`: gs-map's ambient samples and the lit world's frame; `GSSimMapVis.frame`, `.update_from`; `GSSimFxGraphics.frame`; `GSSimAudioDesk.reap`; `GSSimShotFrame.trace_ray`. Fewer script steps a frame and a shot |
| 380 | `GSSimVehicleWire.pull_pad`, `GSSimSnapshotHold.flush`, `GSSimFcBridge.send_props` and `GSSimDropShots` (`hook`): a pad's vehicle, a poll's snapshots, the moved props and the pushes traced shots give dropped weapons, each in one call. |
| 381 | `GSSimNpcSpawnerTick`: gs-npc's spawner tick, candidates, repath answers and reclaim sweep; `GSSimPrey.feed`, `.feed_group`; `GSSimNpcSteer.flush_queue`. The FC and Zombie Zone hordes run the spawner without a script step | |
| 382 | `GSSimPickupReach.respawn`, `.sweep_field`, `.reachers_of`, `.takers_of`: gs-loadout's pickup field, respawns and sweeps, in Rust; Fatal Contact's drop tick no longer calls it |
| 383 | `GSSimArmedTurn` (a tick of the guns in Smash Copter, Deathrun, Wipeout and Prop Hunt, and the gun a client draws), `GSSimHungerFeast` (monsters eating monsters), `GSSimPlaylotHeld` (held players, smoke and fire, the armed NPC list), `GSSimRoundClock.grace`; the murderers’ blood is part of `GSSimRoundClock.mystery` |
| 384 | `GSSimShotFrame.use_shot`, `.use_seen`, `.report`, `.smoke`, `.smoke_on`: fc-weapons' whole shot, its report, layered sound, crowd limit and barrel smoke, in one call |
| 385 | `GSSimMapVolumes.step(owner, bodies)` and `step_world(world, bodies)`, `GSSimMapFilter`: the whole tick of a map is native, script runs only for an entry, an exit and an output that fires |
| 386 | `GSSimShotCrowd.used`: one use of a gun on the shot crowd, its class rows, its pooled GameSpice FX flash and what it hit, picked in Rust; `GSSimShotFrame` draws its shots through it without a script step |
| 387 | `GSSimPackClock` (npc-bugged-up and zz-historical-monsters tick and prey), `GSSimMedievalFrame` (zz-medieval-weapons frames), `GSSimPrey.targets_within` |
| 388 | A server input queue counts `overflow_count`: commands it dropped past its capacity before the simulation took them |
| 389 | `GSSimLookAtMeLook` (`show_only`, `step`, `target`, `lift`), `GSSimBusesDraw.wheels`, `GSSimDeliverySound.frame`, `GSSimPlaylotEffects.frame`, `GSSimSides.both/run_out`, `GSSimDirectorStress.gather_report`. |
| 390 | `GSSimNpcDirector.tick` / `choice` / `target` / `count_threats` / `report_rows`, `GSSimNpcAiSquad.prune`, `GSSimNpcHeat.keep`: the NPC director's whole tick, the squads' prune and the heat keeper's tick |
| 391 | match tick: `GSSimMatchTick.tick/check_live` (`GSMatch.tick`: state gates, clocks, stock win check; script on a changed state, a due respawn and a mode's own `_round_outcome`) |
| 392 | `GSSimAirdriftRides.drive`, `GSSimAirdriftTails`, `GSSimFcPropGuns.follow`, `GSSimRideBook.wedged`: Airdrift's bots, held blocks and shot tails, one call each a tick or frame. |
| 393 | `GSSimRigHooks.record_use` and `view_used`: a use of a Fatal Contact weapon counted, kicked, cycled and drawn in Rust. The switch start, the kept command and the tick context of an `AwWeaponRig` are native too |
| 394 | `GSSimRoundReplay` kind 2: Wipeout's final killcam, recorded and replayed by the key of `players` |
| 395 | wave schedule, brute music, seat view: `GSSimDirectorWaves.tick`, `GSSimZzMusic.advance`, `GSSimVehicleEye.seen` (`GSVehicleCamera.view` whole: cameras entry, kick, chase, walls); Zombie Zone's NPC worker counts are followed in Rust |
| 396 | a bot aboard a vehicle: `GSSimVehicleMind.think` (`GSVehicleCrew.think` whole: aim and arcs, route, driver, pilot and its rays); Fatal Contact's riding bots ask it without the script |
| 397 | the weapon packs' watched shot and spent cases: `GSSimRigHooks.world_fired`, `world_fired_at`, `world_line`, `world_muzzle` (`AwWorldModel.on_fired`, `on_fired_at`, `shot_transform`, `muzzle_transform` whole); `GSSimShotFrame.fly_shells`, `reseat_later`, `reseat`; `fc-weapons` drops its own shell flight |
| 398 | `GSSimCourseTick.walk`: a course's players moved in one call (command, hull view, roster walk, ghost replay). `GSSimPlaylotHands`: `command` hands each connected player its command, `run` runs the tool in each hand |
| 399 | `GSSimFcDropFrame`: Fatal Contact's dropped things, stepped by a node of their own (`GSSimFcDrops.frame` is gone). `GSSimFxGraphics.step_dynamic`: one step of the render scale. `GSSimMapMovers.view` draws physics boxes and pose-less movers itself |
| 400 | `GSSimFcDrops.animate`: starts the node that steps the drawn drops, making it with the first one |
| 401 | `GSSimAudioEar.roof_step`, `roof_feed`, `follow_roof` (`GSAmbienceRoof`, `GSAmbienceDirector.follow_roof` whole); `GSSimRoomRays.probe` banks the time between steps itself (`GSAudioEnclosure.step` whole). Client frames ask the footsteps, the music's shape, the effects' desk and the blood pool in Rust. `GSSimFcDrops.show` replaces `animate`: it places the model too |
| 402 | `GSSimMatchTick.net_pull`: the replicated match state, copied in one call a tick |
| 403 | A client snapshot, its unchanged list, the interpolator push and the clock are read in Rust; `GSNetSnapshotBatch` is only asked to hold an entity. A stock interest strategy is ranked, prepared and capped without a script call; a game's own is asked only for what it overrides. Needs no new class |
| 404 | `GSSimGoals.ticker`: the playtime clock's own node. `GSSimFcInbox` and `GSSimFcLinkIn`: a client's snapshots and events from the RPC to GameSpice Net. `GSSimAudioFrame`: a sound manager's frame; `GSSimFcAudioFrame`: Fatal Contact's. `GSSimShotTally.resolved`: a whole shot filed in one call |
| 405 | `GSSimMapClock` (`GSMapSession.advance`, `GSMapTimeLimit.advance`): a map's time limit counted down in Rust; the script hears of the warning and the end |
| 406 | `GSSimZzHarmGate`: the harm gate of a Zombie Zone server in Rust. The horde tick, the wave rules and the crowd read counts, caps, box effects, ladders and the bodies' tick start from fields; `ZzHorde._begin_bodies`, `ladder_speed`, `wave_brutes`, `ZzSurvival._note_wave` and `_brutes_total` are no longer called. |
| 407 | `GSSimPlaylotDrive` (the local player's physics tick and the drawn gun's quiet clock), `GSSimPlaylotShots` (what fired shots do to toys, monsters, panes and props, and who walks over a dropped gun), `GSSimPlaylotFrame` (the client's drawn frame). `GSSimPlaylotHands` and the soldiers no longer call `_on_rig_used` and `npc_shots_fired` |
| 408 | `GSSimPlaylotShots.pick_up(layer, lift)`: tells Playlot's weapon layer who walks over a dropped gun. It replaces 407's `takers`, which no release had |
| 409 | `GSSimMapVis.ticker`, `GSSimLitWorld.ticker`, `GSSimVehicleDebris.ticker`, `GSSimVehicleAnim.ticker` (with `feed` and `frame`), `GSSimPropField.ticker`, `GSSimToyKnocks.ticker` (with `run`): nodes that run them each tick or frame; `GSSimToolLens`: the frame of a tool view. Additive |
| 410 | The end of a bot's think in Rust: `GSSimBotSeats` takes a finished think, a death and a respawn into `GSBotBrain` itself, and `GSSimBotMind.think_taken`, `think_end`, `think_free`, `think_stuck`, `think_side_floor`, `think_walked`, `think_standoff`, `style_taken`, `tricks_count`, `unstick_take`, `life_dead`, `life_respawned`, `life_forget` and `life_body_out` do the same for the thinks script still walks |
| 411 | What a bot sensed goes into `GSBotBrain`'s fields in Rust: `GSSimBotMind.sense_taken`, `sense_seen`, `sense_hurt` and `memory_take`, and `GSSimBotSeats` calls the script's `_sense_apply` and `_memory_push` only for a class that has its own. Additive |
| 412 | `GSSimDeliveryTick.step_traffic` (every road's cars in one call; it replaces `bodies`) and `GSSimBusesTick.each` (players ticked where the rows do not run). `GSSimArmedTurn` calls a class's own `_shoot_toys`, `_note_hits`, `_shoot_io`, `_charge_for_decoys` and `_break_furniture`, with `charge` and `press` as their stock bodies; `GSSimBuses.take_turns` its own `driver_of`, `_hit_runners`, `_roof_of`, `_touch` and `_break_props_under`, with `hit_runners`, `touch_runner` and `roof_of`; the stand-ins its own `stand_in_skill` |
| 413 | A bot's think that stops for a vantage point goes on in Rust: `GSSimBotMind.think_ask` (all of `GSBotBrain._think_ask`) and `vantage_taken` (`_style_vantage`); `GSSimBotSeats` calls the script's `_think_ask` only for a class that has its own. Additive |
| 414 | The walks a bot's think leaves to its brain are in Rust: roaming, the way to a goal or a waypoint, the turn with it and the way into cover (`GSBotBrain._body_rest`). `GSSimBotMind.think_roam`, `think_toward`, `think_set_move`, `think_drift`, `think_style_look`, `think_cover`, `think_hide` and `think_legs` are the brain's methods of those names. Additive |
| 415 | gs-stats' event feed is in Rust: `GSSimStatFeed` reads a resolved shot or an applied hit off its object, finds its players and breakdown cells and files every reading in `GSSimStatTally` itself (`shot`, `damage`, `outcome_of`, `walls_of`, `zone_of`, `penetration_of`, and the plain `hit`, `penetration`, `wall`, `outcome`). `GSSimStatTally.limit` and `offer` hold a counter that has a minimum, a maximum or a rate. `GSSimAssists` keeps who hurt whom for `GSStatsPoints`. Additive |
| 416 | `GSSimStatTally.add_stat` reads a stat's bounds, rate and type off its `GSStatsDef`, and `offer_from` is `prime` and `offer` in one call. Additive |
| 417 | What an NPC brain, path and drive did in GDScript between thinks is in Rust. `GSSimNpcPaths`: `path_toward` (the spawner's repath policy, the queued or inline search, the next point), `advance`, `needs_repath`, `set_points`, `go_rough`, `is_rough`. `GSSimNpcSteps`: a brain's `steer_along_path`, `steer_toward`, `face`, `halt`, `target_position`, `tune`. `GSSimNpcDrive`: `take_pressed`, `direction`, `wish_velocity`. `GSSimNpcSync`: `GSNpcNetSync`'s `pull`, `apply` and quantising. `GSSimNpcSteer.open_queue`; `GSSimNpcAiMotion.crowd_separation` and `crowd_spaced` refill the crowd themselves; `GSSimNpcAiThink.advance`. Additive |
| 418 | `GSSimFcSend`: Fatal Contact's server sends its events (`event`, `encode`) and GameSpice Net's packets (`packet`, a `send_fn`) to its clients. Additive |
| 419 | `GSSimDirectorWaves.seconds_left`, `remaining` and `daylight` answer a wave schedule's reads. Additive |
| 420 | `GSSimBotMind.think_whole`: GameSpice Bot's `GSBotBrain.think` for one bot, from its senses to its intent, with a learned policy too. Additive |
| 421 | `GSSimPlaylotView` and `GSSimPlaylotWrist`: Playlot's drawn view (the multi-tool's hold, mounts, sway, raise and fit to the arm, the first-person arms, the player's own gun, the edit box and the tool beams). A client's own `_multi_tick`, `_multi_present`, `_fit_selection_box`, `_present_tool_beam` and `_present_view_arms` still replace theirs. Additive |
| 422 | Native engine callbacks for Fatal Contact, gs-net and the player controllers. The stock client, server, player prediction, snapshot application and input paths enter their Rust implementations directly. Additive |
| 423 | Map I/O delivery, mover orders, train and spinner clocks, blocked bodies and volume binding in Rust. Adds `GSSimMapMotion`, `GSSimMapPress` and queue methods on `GSSimMapIo`. |
| 424 | First-person weapon frames, grip placement, glove meshes and rigged arms in Rust. Adds `GSSimAwViewNode`, `GSSimAwArms` and `GSSimAwRig`. |
| 425 | Weapon effect, sound, reload and world weapon ticker nodes. Rust owns frame callbacks, active and idle membership and state transfer. |
| 426 | Native reload composition binding and direct frame sampling for hands, magazine, bolt, cover and drum. |
| 427 | Fatal Contact process boundaries, launch commands and solo owner detection use native engine callbacks. |
| 428 | Fatal Contact resident player row binding, health, team, weapon and gate updates run in Rust. |
| 429 | Native bot contact tables, lazy view synchronization and direct contact gathering in Fatal Contact. |
| 430 | Native GSBotWorld sight preparation, sensed contact lookup, smoke expiry and sound access. |
| 431 | Native surf ride selection, recorded controls, pilot lookup and Fatal Contact ride watch dispatch. |
| 432 | Engine-owned camera boom and fade, dropped weapons, tracers, knife mirror and draw, and scope updates. |
| 433 | Native humanoid figure ticking and animation batch dispatch, worn models, ragdoll interpolation and body break fading. |
| 434 | Native FPS tuning rows, speed and jump calculations input rows, rest stamps, single ticks, ground settlement and map volume body setup, including physics, flat and hull body synchronization. |
| 435 | Move arsenal carry, capacity and slot updates into Rust. |
| 436 | Use native network readers, writers, bounded fields and snapshot framing. |
| 437 | Run weapon lane decisions, resident roster updates and fire-mode refreshes natively. |
| 438 | Use native lag-compensated hull views, body bindings and single-mover feet queries. |
| 439 | Move weapon selection, reloads, fire selectors and ammo spending to Rust. |
| 440 | Run FPS controller ticks, crouch, noclip, modifier expiry, custom movement and deferred batch rows in Rust. |
| 441 | Move replicated value codecs, quantisation, prediction checks and snapshot gathering to Rust. |
| 442 | Use native map prop collection, chunking, instancing and static mesh merging. |
| 443 | Run stock weapon behaviour, firing, loan and rest handling natively. |
| 444 | Run surf forecasts, pilot turns, copied states and course scoring through native simulator paths. |
| 445 | Move input wire, neutralisation, prediction dispatch, firing commands and reticle offsets to Rust. |
| 446 | Move map visibility, shadow proxy and trail frame callbacks to Rust. |
| 447 | Plan bot goals, publish team flag state and compute muster stages in Rust. |
| 448 | Move weapon motion, deployment, charge, reload and aim handoff to Rust. |
| 449 | Use native network packet dispatch, bounded event and request codecs, snapshots and RTT. |
| 450 | Configure and advance network clocks, snapshot sampling and clock notes natively. |
| 451 | Move bot style selection, phase transfer, profile setup and resident brain state into Rust. |
| 452 | Use native map entity inputs, reporting, timers and soundscape origins. |
| 453 | Move game weapon view motion, camera punch, ADS and scope caching to Rust. |
| 454 | Move network interpolation, snapshot batch admission, replay and input mirror dispatch into Rust. |
| 455 | Handle trigger entry, exit, repeated damage and teleportation natively. |
| 456 | Move drop recovery, settling, cleanup, shot and blast impulses to Rust. |
| 457 | Run controller batches, motor row setup, player dispatch and event derivation natively. |
| 458 | Dispatch ledger reloads, acknowledgements and roster history in Rust. |
| 459 | Move weapon prompts, pickup, ammunition transfer and hold-to-swap into Rust. |
| 460 | Run map presses, spectator use, bomb fuses and charge visuals in Rust. |
| 461 | Drive character locomotion, animation playback and sprite sheets in Rust. |
| 462 | Handle game link packets, loopback, command batches and latency in Rust. |
| 463 | Rank network interest and maintain distance caps and hysteresis in Rust. |
| 464 | Move active map volumes, geometry and soundscapes to native dispatch. |
| 465 | Move inventory, death drops, throws and pickup pooling into Rust. |
| 466 | Move grid interest, strategy caching and thinning into Rust. |
| 467 | Move spawn timers, group limits and weighted weapon draws into Rust. |
| 468 | Handle map shot rays, breakables, physical boxes and glass in Rust. |
| 469 | Bind and settle humanoid poses, support grips, weapon changes and worn models in Rust. |
| 470 | Run bash rays and weapon accuracy reads directly in Rust. |
| 471 | Replicate vehicle mounts, pads and seat state through native tables. |
| 472 | Read player eye, motion and idle posture natively for weapon updates. |
| 473 | Handle map carry, teleport, landing and damage transactions in Rust. |
| 474 | Present Fatal Contact crowds, figure motion and weapon windup through native batches. |
| 475 | Drive the main-thread job budget and worker completion queue from Rust. |
| 476 | Encode Fatal Contact events, hits, match state and respawn requests in Rust. |
| 477 | Run native weapon action poses, muzzle follow and shot effects. |
| 478 | Run Wipeout map movement, damage, use and replay in Rust. |
| 479 | Dispatch Fatal Contact requests, voice and prop updates natively. |
| 480 | Move network manager frame, snapshot and cleanup entry points into Rust. |
| 481 | Resolve and advance ballistic shots through the native weapon bridge. |
| 482 | Run roster weapon turns, shot resolution, parachutes and regeneration natively. |
| 483 | Move prop physics, field updates, transport and impact handling into Rust. |
| 484 | Run Wipeout roster movement, replay, hazards and course poses natively. |
| 485 | Run native idle posts, drop sweeps, jail checks and thrown knife ticks. |
| 486 | Drive network clock reads, sync and sampling in Rust. |
| 487 | Move identity pose, authority, registry and despawn handling into Rust. |
| 488 | Dispatch bot coasting, recoil, contact plans, intent merging and command tables in Rust. |
| 489 | Use native interpolation buffers, view targets and counters. |
| 490 | Drive network prediction and correction reporting from Rust. |
| 491 | Run native weapon definitions, world seat updates, rig clocks and wall handling. |
| 492 | Move bot route queries, island connectivity and search budgets into Rust. |
| 493 | Read bot contacts, cover sight, walkable ground and surf routes through native queries. |
| 494 | Move Wipeout tick, player outcomes, pickups, bot steering and match clock into Rust. |
| 495 | Move fallback weapon turns, rig state, protection and vital writes to native dispatch. |
| 496 | Handle registry dispatch, latency endpoints and network stats natively. |
| 497 | Handle snapshot acknowledgements and network input buffers natively. |
| 498 | Run player roster fill, head passes, walk lanes, motor returns and turn handoffs directly in Rust. |
| 499 | Move network rewind, history sampling and restoration to native code. |
| 500 | Move attachment codecs, refits, trades and weapon state replication into Rust. |
| 501 | Use native network behaviour reads, peer views and extrapolation. |
| 502 | Move Wipeout network ticks, prediction and seat updates into Rust. |
| 503 | Move world weapon animation, fitting updates, wake and reload timing into Rust. |
| 504 | Record falls and rewind history and advance match air directly in Rust. |
| 505 | Dispatch network event and request bodies through the native transport node. |
| 506 | Run vehicle crews, collision damage and vehicle and prop transport natively. |
| 507 | Wire weapon rig signals and reload, switch and fire audio directly in Rust. |
| 508 | Resolve vehicle shots, sky exclusions, friendly fire and hull damage in Rust. |
| 509 | Drive Wipeout client, camera, crowd, weather and world frames from Rust. |
| 510 | Keep scoreboard counters, team totals and score queries native. |
| 511 | Run grenade blasts, blindness and utility effects through native damage paths. |
| 512 | Drive seated prediction, camera kick, rider display and gun HUD directly. |
| 513 | Send match, map, projectile, kill and hit events through native network handlers. |
| 514 | Route local vehicle keys, slot cycling, scope checks and prop requests through Rust. |
| 515 | Run Wipeout server dispatch, match clock, stand-ins and hit events natively. |
| 516 | Keep network send latency, ACKs, roster and budget accounting native. |
| 517 | Cast vehicle blast visibility, apply splash and handle sky exclusions natively. |
| 518 | Run knife charging, sweeps, pickup and wound presentation in Rust. |
| 519 | Run Wipeout combat, listener and roaming natively and cycle the equipped sight. |
| 520 | Own Fatal Contact bridge input, snapshots, draws and events in native transport. |
| 521 | Draw name tags and health bars, sweep team glow and cycle sights in native frames. |
| 522 | Resolve command targets, interpolation and unsent players in Rust. |
| 523 | Move scope overlays, ocular caching and camera projection into native frames. |
| 524 | Move Wipeout replay, phase entry, animation and announcer timing to Rust. |
| 525 | Use native packet framing and movement encoding for Zombie Zone. |
| 526 | Move guidance locks, mine and flare messages, flight rows and detonation into Rust. |
| 527 | Run held weapon changes, fitting, aim, quick throw timing and world models natively. |
| 528 | Keep player turn completion, hull filing, hurt volumes, healing and resupply native. |
| 529 | Drive Zombie Zone map lighting, camera fog, sky and hazards natively. |
| 530 | Move Zombie Zone bridge ticks, input, packet delivery, clock and voice into Rust. |
| 531 | Drive Zombie Zone weapons, carry modifiers and ballistics from native rows. |
| 532 | Drive Zombie Zone crowd, corpses, flying entities and fades from native world frames. |
| 533 | Run Zombie Zone server entry, seat pulls and mirror updates through shared transport. |
| 534 | Use native Zombie Zone seat pulls and server command dispatch. |
| 535 | Move Zombie Zone shots, grenade clocks, knife release and bullet flight into Rust. |
| 536 | Drive Zombie Zone survivor lanes, bot decisions, gait and sight in native roster passes. |
| 537 | Receive Zombie Zone clocks, survival, objectives, navigation and props via Rust. |
| 538 | Resolve Zee ADS, wall cache and weapon rig state in Rust. |
| 539 | Run Zombie Zone map mechanics, doors, prop physics, wind and knives natively. |
| 540 | Connect Zombie Zone bot, pin, survivor and horde ticks to the native tables. |
| 541 | Emit Zombie Zone combat, hazard, map audio, loot and survival signals natively. |
| 542 | Keep Zombie Zone player and bot map movement and water queries native. |
| 543 | Route round, possession, pickup, hazard and barricade envelopes natively. |
| 544 | Move Zee rig art, reload, fitting, magazine and snapshot presentation into Rust. |
| 545 | Route Zombie Zone hands, voice, requests, notices and rewind through Rust. |
| 546 | Run Zombie Zone warp, volume, push and automatic door contact rules natively. |
| 547 | Run Zombie Zone phase, survival, combat, item, spectate and hazard ticks natively. |
| 548 | Keep Zee shot, port, muzzle, recoil, swing and belt motion native. |
| 549 | Animate Zombie Zone LOD, tracked voices and tongue transforms in native frames. |
| 550 | Route Zee weapon signals, handling sounds and rig callbacks natively. |
| 551 | Run wind, gusts, snow, precipitation and Zombie Zone weather snapshots natively. |
| 552 | Own Zombie Zone game, client frame and physics callbacks and survivor command sampling in Rust. |
| 553 | Handle Zombie Zone voice, deaths, chat, shop and NPC packets in Rust. |
| 554 | Handle Zee aim input, scope preferences, zoom and lens state natively. |
| 555 | Publish Zombie Zone spawns, removals, survival snapshots and dry cues natively. |
| 556 | Move Zee shot effects, shell flight, ejection and report audio into Rust. |
| 557 | Process hazard pools, fire damage, victim queries and survival state in Rust. |
| 558 | Own shared game transport and Playlot command, event and request framing natively. |
| 559 | Use native sight controls and view-arm poses for Zombie Zone and Fatal Contact. |
| 560 | Move Zombie Zone pickups, cooked grenades, launcher rounds and horde shot timing to Rust. |
| 561 | Move Playlot network loops, command batches, voice, packet routing, hull history and seat sync to Rust. |
| 562 | Move Zombie Zone toy impulses, crate modifiers and support hits to Rust. |
| 563 | Move Zombie Zone grenades, explosions, turret attacks and rolling hits to Rust. |
| 564 | Move arsenal slot cycling and Zombie Zone grenade selection to Rust. |
| 565 | Move Playlot bag replication, sequence packets and inventory decoding to Rust. |
| 566 | Move tracer segments, Zombie Zone bullet mirrors and tracer setup to Rust. |
| 567 | Own Zombie Zone keyboard, mouse, spectator input and slot selection in Rust. |
| 568 | Move Zombie Zone sky, flight planning, strikes and meteor showers to Rust. |
| 569 | Move downed selection, slot caching and drawn hand setup to Rust. |
| 570 | Move Zombie Zone view motion, landing cues and slide callbacks into Rust. |
| 571 | Move Playlot fixed-step simulation, client turns and projectile flight into Rust. |
| 572 | Move Zombie Zone weapon audio subscriptions and presentation into Rust. |
| 573 | Move fitting conformance, carry changes and swap callbacks to Rust. |
| 574 | Move Zombie Zone use targeting, prop hints and trader proximity into Rust. |
| 575 | Move Zombie Zone attacks, pin damage, grabs, hazards and knockback to Rust. |
| 576 | Move Playlot prediction, ADS speed, hull rewind and snapshot conversion into Rust. |
| 577 | Move Zee bash handling into native weapon turns. |
| 578 | Move Zee first-person, charge, shot and held-world frames to Rust. |
| 579 | Move queued figure animation and health tag drawing into Rust. |
| 580 | Move Zombie Zone projectile landings, drops, lures, bile and slams to Rust. |
| 581 | Move Playlot packet events and shared player death records into Rust. |
| 582 | Move flashlight switches, beam ranking, touch controls and killcam recording into Rust. |
| 583 | Move Playlot requests, weapon drop mirrors and shared chat encoding into Rust. |
| 584 | Move Zee muzzle flashes, beams, tracers and impact effects into Rust. |
| 585 | Move spectator camera, viewer queries and drawn Zombie Zone eye poses into Rust. |
| 586 | Move Zee shot-side model, release and muzzle bounds handling into Rust. |
| 587 | Move Zombie Zone prop carrying, use priority and explosion impulses into Rust. |
| 588 | Move Playlot prop and NPC publication, mirror lookups and motion timing into Rust. |
| 589 | Move wall and damage filing, Zee posture and controller lookups into Rust. |
| 590 | Move Zombie Zone stand-in quotas, deterministic bot names and vote clocks into Rust. |
| 591 | Move Zombie Zone mover, button and volume input dispatch into Rust. |
| 592 | Move Zombie Zone NPC damage listener into Rust. |
| 593 | Move Airdrift command, voice, prediction, snapshots and bridge ticks into Rust. |
| 594 | Move Zee attachment dressing, optics bounds and muzzle reach into Rust. |
| 595 | Move HUD timing, spectator labels, screen overlays, hurt and status effects into Rust. |
| 596 | Move weight modifier updates and replication into Rust. |
| 597 | Move Dangerous Delivery driver, traffic, weather and road samples into Rust. |
| 598 | Expose stock fire modes and selection for native HUD updates. |
| 599 | Move Airdrift fixed-step simulation, hunter roster, combat and replay teleports to Rust. |
| 600 | Move Dangerous Delivery drivetrain, steering, brakes and grip into Rust. |
| 601 | Move Zombie Zone HUD clocks, health, team, stamina, use and loadout updates into Rust. |
| 602 | Move Airdrift combat signals, weapon drops, match clocks and spectator packets to Rust. |
| 603 | Move arena watched reloads, audio and muzzle positioning into Rust. |
| 604 | Move Dangerous Delivery boulder spawning, payment and collision placement into Rust. |
| 605 | Move Airdrift killview, spectate and movement requests into Rust. |
| 606 | Move HUD cover checks, inventory preview, weapon thumbnails and pickup labels into Rust. |
| 607 | Move Dangerous Delivery hazard warnings, strikes and wind into Rust. |
| 608 | Move Airdrift hunter replication and spectator roster updates into Rust. |
| 609 | Move humanoid carry state, pose and finger easing into Rust. |
| 610 | Move horde reachability, stuck mover sampling and spawn culling into Rust. |
| 611 | Move Dangerous Delivery physics, walker and bridge inputs into Rust. |
| 612 | Move mounted monster target selection, attacks and slows into Rust. |
| 613 | Move timer manager frames, mover batches and replay results into Rust. |
| 614 | Move arena carry handover, support grip and shot lookup into Rust. |
| 615 | Move Airdrift timer packets and signals into Rust. |
| 616 | Move Dangerous Delivery camera, wheel audio and driver frame to Rust. |
| 617 | Move NPC path batches, parallel searches, filtered retries and smoothing into Rust. |
| 618 | Use native query records for immediate and deferred NPC paths. |
| 619 | Move timer transitions, zones, player ticks and replay rows to Rust. |
| 620 | Move Dangerous Delivery roster, voting, HUD and garage layout to Rust. |
| 621 | Move zombie waypoint assignment, choke counts and annotation scheduling into Rust. |
| 622 | Move shot layering, playback, enclosure probing and FX allocation to Rust. |
| 623 | Move Hungario command sanitisation, edges and packet layouts into Rust. |
| 624 | Move Dangerous Delivery audio loops and rear braking grip into Rust. |
| 625 | Move Zombie Zone body enrollment, limb scaling and melee damage into Rust. |
| 626 | Move Dangerous Delivery trip views and unlocked routes into Rust. |
| 627 | Move spent case meshes, materials, PCM lookup and impact audio into Rust. |
| 628 | Run Hungario network turns, prediction, grid, combat and scores in Rust. |
| 629 | Pool muzzle flashes and restart weapon particles and animation in Rust. |
| 630 | Move Hungario snapshots, interpolation and interest selection to Rust. |
| 631 | Own Playlot client callbacks, command sampling, weapon turns, interpolation and beacons in Rust. |
| 632 | Decode Hungario field updates and deliver reliable world events in Rust. |
| 633 | Run first-person charge, scoped lighting and lens updates in Rust. |
| 634 | Apply Hungario field changes, scatter slots and refill in Rust. |
| 635 | Handle Zee room probes, weapon audio layers and shot tails in Rust. |
| 636 | Run Smash Copter server simulation, crews, flight, platform loads and bots in Rust. |
| 637 | Draw Playlot camera motion, flashlights, liquid crossings and effects in Rust. |
| 638 | Share native weapon art profiles and recoil tuning across Arena and Zee. |
| 639 | Route Prop Hunt commands, events and requests through native networking. |
| 640 | Route Playlot input, touch, mouse motion, prop rotation and selector controls in Rust. |
| 641 | Move weapon fitting swaps, attachment sockets and ocular geometry to Rust. |
| 642 | Dispatch Smash Copter and Prop Hunt turns through the native game bridge. |
| 643 | Run Prop Hunt worlds, players, bot turns, weapons, projectiles and beacons in Rust. |
| 644 | Run Playlot wrist devices, palm effects, held arms and selection geometry in Rust. |
| 645 | Drive weapon model equipment changes, shadows and support hands in Rust. |
| 646 | Run Prop Hunt client prediction, presentation and authoritative seat dispatch in Rust. |
| 647 | Move Smash Copter client input, camera and module dispatch into Rust. |
| 648 | Move Playlot module, arena, downs, stipends and wave scheduling into Rust. |
| 649 | Apply native Prop Hunt events and snapshot mirrors for Prop Hunt and Smash Copter. |
| 650 | Share first-person equipment, pose setup and model cache handoff in Rust. |
| 651 | Calculate weapon hip hold, grip coverage, scale and convergence natively. |
| 652 | Update Playlot HUD, sight overlays, ropes, balloon lift and shot acoustics in Rust. |
| 653 | Draw Playlot timer, checkpoint, track and movement statistics in the native HUD. |
| 654 | Run Smash Copter cannon, drops, specials, quakes and platform impacts in Rust. |
| 655 | Handle Hide and Seek bridge, input, voice, clock and packet routing in Rust. |
| 656 | Fit weapon sight lines and update model aim in Rust. |
| 657 | Own Smash Copter world, rotor, client and HUD engine callbacks in Rust. |
| 658 | Calculate iron sight lines, markers and grip spans in Rust. |
| 659 | Move Hide and Seek movement, collisions, bot turns and hull history into Rust. |
| 660 | Drive Airdrift client clock, render poses, prediction corrections, lights and spectator cameras in Rust. |
| 661 | Run Hide and Seek client input, interpolation, camera and drawing in Rust. |
| 662 | Cache first-person weapon materials and switch layers and reveal passes in Rust. |
| 663 | Route Airdrift client input, server module turns and solo kill views in Rust. |
| 664 | Handle Hide and Seek reliable events, door updates and snapshots in Rust. |
| 665 | Run Buses from Hell world, movement, impacts, horns and player tools in Rust. |
| 666 | Draw Airdrift HUD, timer, key display and spectator layout in Rust and share HUD timing with Playlot. |
| 667 | Move Murder Mystery network bridge, command layout, packet routing and clock to Rust. |
| 668 | Apply live weapon material finishes and matte overrides in Rust. |
| 669 | Store and restore first-person weapon models with native cache eviction. |
| 670 | Run Murder Mystery authority and offline round turns in Rust. |
| 671 | Route Buses from Hell bridge, seat commands and snapshots through Rust. |
| 672 | Move Murder Mystery camera, held and dropped gun presentation and client input to Rust. |
| 673 | Run Deathrun course, round, bot, player, trap and combat ticks in Rust. |
| 674 | Move weapon reload completion, held rounds and clip ejection to Rust. |
| 675 | Run Buses from Hell client, HUD, wheels, hammer and blast frames in Rust. |
| 676 | Handle Deathrun bridge ticks, voice, commands, clocks and snapshot dispatch in Rust. |
| 677 | Start held and watched reloads with native positioning and audio cues. |
| 678 | Deliver Murder Mystery private roles, room events and seat interpolation in Rust. |
| 679 | Build weapon reload timelines, hand keys, anchor weights and tracks in Rust. |
| 680 | Run Look At Me bridge, lift prediction and wire dispatch in Rust. |
| 681 | Drive Deathrun client physics, drawn gun, camera, course interpolation and lights in Rust. |
| 682 | Plan magazine and pistol reload phases in Rust. |
| 683 | Run Buses from Hell recovery, hammer, blast, shot impulses and spectator camera in Rust. |
| 684 | Build native reload plans for revolvers, bolts, launchers, tubes and belts. |
| 685 | Build native rear tube and cylinder reload phases. |
| 686 | Handle Deathrun touch, wheel, spectator input and round HUD in Rust. |
| 687 | Share native bot quotas, name selection, player counts and vote dispatch across minigames. |
| 688 | Run Look At Me world and client frames in Rust. |
| 689 | Route Buses, Smash Copter and Look At Me messages through native handlers. |
| 690 | Build held and watched reload parts and magazine geometry in Rust. |
| 691 | Move weapon belt, magazine and lens placement and mesh invalidation into Rust. |
| 692 | Bind Buses and Smash Copter gameplay signals and feedback to native transport. |
| 693 | Decode Deathrun gameplay messages and encode round, hit, trap and weapon signals in Rust. |
| 694 | Resolve weapon support hand reach, grip and feed timing in Rust. |
| 695 | Move Buses routing, road changes, steering and chassis dispatch into Rust. |
| 696 | Run template frames and networking in Rust and share native hull sampling with Deathrun. |
| 697 | Move weapon equip stages and glove texture sampling to Rust. |
| 698 | Move shared game module, client and solo server callbacks into Rust. |
| 699 | Run prop lifetime, breakage, hammer impacts and live lists natively. |
| 700 | Move Deathrun player stepping, course carry, replay and offline command sampling into Rust. |
| 701 | Split weapon meshes and weld magazine geometry natively for held and watched models. |
| 702 | Resolve spectator participants, poses, team and life state natively. |
| 703 | Use native message wire hooks for shared game, avatar, map and workbench traffic. |
| 704 | Mount weapon attachments, scope visibility and watched rockets in Rust. |
| 705 | Move platform collapse, parking, snapshot changes and blast damage into Rust. |
| 706 | Run module clocks, roster checks, pings and vote hooks directly from Rust. |
| 707 | Build weapon scope mounts, optical glass and viewports natively. |
| 708 | Drive Hungario client clock, offline bots, touch input, commands and presentation from Rust. |
| 709 | Move Hungario camera, layered drawing, beacons and falls into Rust. |
| 710 | Move optic materials, reticles, emitters and lens treatments to Rust. |
| 711 | Run Hungario authority module, hunter steering, hazard and vote ticks in Rust. |
| 712 | Bind Zombie Zone map events, scoring, hazards and body recovery in Rust. |
| 713 | Move shell pool creation and watched reload audio and magazine fitting into Rust. |
| 714 | Handle chat history caps, sender matching, copies and local mute changes in Rust. |
| 715 | Move HUD polling, eased stat bars and Hungario minimap and match display into Rust. |
| 716 | Decode shot audio and apply first-person flash depth natively. |
| 717 | Move Fatal Contact projectile ownership, prop blasts and roster refresh into Rust. |
| 718 | Prepare shot effects, tracers, materials and light budgets in Rust. |
| 719 | Expose native weapon selection to game death handling. |
| 720 | Move voice capture, playback, jitter, mutes and packet admission to Rust. |
| 721 | Synthesize arena and Zee shot sounds natively. |
| 722 | Cache own-sight mesh geometry, fitted optic sizing and dot placement. |
| 723 | Route game voice controls, speaker mutes, server relay and capture natively. |
| 724 | Build iron sight mesh, normals, paint and UVs natively. |
| 725 | Use native death, use cancellation, drop and spectator transitions in Zombie Zone. |
| 726 | Drive Fatal Contact HUD frames, radar, scopes, abilities and damage feedback from Rust. |
| 727 | Use native weapon drop mirrors and Prop Hunt weapon packet handling. |
| 728 | Run thermal scope checks, shaders and relight callbacks in Rust. |
| 729 | Move Zombie Zone death reactions, target forcing and infected state changes into Rust. |
| 730 | Build stock sight cuts and red dot parts natively. |
| 731 | Move Zombie Zone loot placement, aging, boxes and kill drops into Rust. |
| 732 | Move Fatal Contact weapon transfers and replay gun, recoil and camera updates to Rust. |
| 733 | Move kill accounting, respawn, win checks and Zombie Zone progression into Rust. |
| 734 | Own weapon stock cuts, sight visibility and reveal passes in Rust. |
| 735 | Run map branches, comparisons, counters, case selection and global state in Rust. |
| 736 | Replay Fatal Contact muzzle effects, ejections and camera kick in Rust. |
| 737 | Move NPC damage, death, reclamation and scheduler wakeups into Rust. |
| 738 | Route game voice, proximity, team and peer readiness callbacks through Rust. |
| 739 | Deliver map events, effects, filters, game controls and brush state natively. |
| 740 | Move sprint bob, ready hold, grenade pins and weapon art transforms into Rust. |
| 741 | Handle map commands, translated operations, template spawning and camera controls in Rust. |
| 742 | Own local FPS input, TPS mouse capture and 2D physics frames in Rust. |
| 743 | Route Zombie Zone horde combat, entity lifetime and maker events natively. |
| 744 | Own live map edits, packet batches and prop updates in Rust. |
| 745 | Move crosshair sampling, spread easing, sight fade and drawing into Rust. |
| 746 | Handle replay weapon swaps, grip fitting and arm contacts in Rust. |
| 747 | Advance vitals, loadout, damage markers and feed expiry in native HUD frames. |
| 748 | Move NPC spawn selection, placement, caps and Zombie Zone release into Rust. |
| 749 | Move weapon finishes, texture copies and Zee depth clipping into Rust. |
| 750 | Move touch controls, ballot animation, chat input and screen navigation into Rust. |
| 751 | Move workbench requests, HTTP polling and connection turns into Rust. |
| 752 | Handle weapon laser construction, camera discovery and mounting natively. |
| 753 | Move director waves, spawning, wake signals, sounds and stress into Rust. |
| 754 | Run server clocks, session timeout sweeps, scoreboard pages and vote frames in Rust. |
| 755 | Move NPC steering, avoidance, character refresh and crowd queries into Rust. |
| 756 | Move live weapon cache, barrel support, muzzle fittings and Zee material lift into Rust. |
| 757 | Merge live arena weapon models and handle headless textures in Rust. |
| 758 | Move navigation search caching and directed traversal links into Rust. |
| 759 | Apply vehicle impacts, tyre wear, wheel losses and debris in Rust. |
| 760 | Move map editing, fly camera, ray selection and gizmos into Rust. |
| 761 | Move Zee arm reach, first-person posing and watched weapon fitting into Rust. |
| 762 | Move shared client pointer events and scene prewarm callbacks into Rust. |
| 763 | Dispatch third-person swings and throw release and resolve watched weapons in Rust. |
| 764 | Move Zombie Zone wave selection, spawn placement and wake delivery into Rust. |
| 765 | Run Prop Hunt, Hide and Seek, Murder Mystery and Wipeout HUD frames in Rust. |
| 766 | Route Zombie Zone specials, brute encounters and survival waves through Rust. |
| 767 | Route Zombie Zone horde alerts, screams, lures and bile targeting through Rust. |
| 768 | Move Fatal Contact weapon signals, recoil and shot effects into Rust. |
| 769 | Run spectator input, targets, free camera and death transitions in Rust. |
| 770 | Move entity maker and NPC scheduler callbacks to Rust. |
| 771 | Route Wipeout, Smash Copter, Buses, Look At Me and template inputs through Rust. |
| 772 | Bind thrown magazine flight and part effects directly in Rust. |
| 773 | Move weapon light binding and first-person hand structure into Rust. |
| 774 | Move Zombie Zone map copies, collision pairs and door logic into Rust. |
| 775 | Handle Prop Hunt, Hide and Seek and Murder Mystery controls in Rust. |
| 776 | Route replicated Zombie Zone map copies through native event handling. |
| 777 | Route Zombie Zone weapon reports and provide cached projectile models in Rust. |
| 778 | Handle wave pacing, cull decisions and Zombie Zone motion nudges in Rust. |
| 779 | Move projectile presentation, debris, weather and course introductions into Rust. |
| 780 | Move spectator game rosters, camera poses and HUD lines into Rust. |
| 781 | Move first-person arm, glove and mesh assembly into Rust. |
| 782 | Move horde registration, threat tracking, map wave outputs and sound drivers into Rust. |
| 783 | Drive spectator tick, target access and life events directly from native hosts. |
| 784 | Handle Zombie Zone hit confirmation, marker flashes, wounds and damage merging natively. |
| 785 | Route spectator requests, private views and remote hit effects through native handlers. |
| 786 | Move Zombie Zone survival stages, restock and round decisions into Rust. |
| 787 | Own Dangerous Delivery world and client callbacks, camera controls, HUD, audio and use decisions in Rust. |
| 788 | Handle Fatal Contact hit confirmation, impact effects and sounds directly in Rust. |
| 789 | Move Zombie Zone infection, expiry and round cleanup into Rust. |
| 790 | Move arena viewer selection, free flight, camera and spectator inputs into Rust. |
| 791 | Share remote shot and late gun reports through native listeners. |
| 792 | Own ambience, positional sound ticks and voice scheduling in native nodes. |
| 793 | Move spectator controls, weapon cleanup, horde recovery and path penalties into Rust. |
| 794 | Move delivery actions, zombie barricades and weapon rig setup into Rust. |
| 795 | Move winner reveal, graphics, roof masks, delivery packets and zombie special attacks into Rust. |
| 796 | Route per-shot line of sight and rewind through native combat handlers. |
| 797 | Run scoreboard layout, NPC scheduling and avoidance in native nodes. |
| 798 | Move weapon slot, ability and key hint updates and damage events into Rust. |
| 799 | Move inventory updates, delivery driver signals, damage and body mirrors into Rust. |
| 800 | Move kill, death, awards and health event callbacks to native combat handlers. |
| 801 | Move score strip, objective presentation, delivery admission and inventory input into Rust. |
| 802 | Use native delivery client feedback and placement signals. |
| 803 | Connect objective completion, CTF events and sweeps directly in Rust. |
| 804 | Own replay playback, killcam input, avatar actions, trail emitters and disaster callbacks in Rust. |
| 805 | Move network admission, ownership and behaviour codec setup into Rust. |
| 806 | Route objective scoring, flag returns and capture events to native match handlers. |
| 807 | Move zombie navigation and horde queries, message serialization and validation into Rust. |
| 808 | Move radio playback and input, Zombie Zone objectives and gate events into Rust. |
| 809 | Move zombie bot loadouts, navigation and minigame command layouts into Rust. |
| 810 | Move medieval weapon, shield and stamina decisions into Rust. |
| 811 | Compare packed game input commands natively. |
| 812 | Move party polling, roster checks and reservation clocks into Rust. |
| 813 | Move NPC pack attacks, state transitions and scheduler lookup into Rust. |
| 814 | Move announcer, effects clocks and medieval arm and projectile callbacks into Rust. |
| 815 | Move bot memory, persona, hand actions and aim solver transitions into Rust. |
| 816 | Move modern weapon frames, profile packets and player net behaviour into Rust. |
| 817 | Move horde navigation polling, route decisions and choke plans into Rust. |
| 818 | Keep remote flashlight placement, ranking, click sounds and shot view bindings native. |
| 819 | Move horde navigation copies, choke ranking and cover selection into Rust. |
| 820 | Use native prediction eligibility and Fatal Contact mirror binding. |
| 821 | Use native client view, spectator, aim sway and nav job callbacks. |
| 822 | Handle modern magazine, sling and network events directly in Rust. |
| 823 | Move bot objective selection, capture sites and think tier setup into Rust. |
| 824 | Move modern and medieval equipment and arm signal callbacks into Rust. |
| 825 | Move navmesh watcher thinning, portal traffic and hiding ranks into Rust. |
| 826 | Move weapon pose, muzzle effects and medieval animation controls into Rust. |
| 827 | Handle unbatched bot decisions, bot clocks and arsenal revisions in Rust. |
| 828 | Move navigation island probes, directed traversal and link filtering into Rust. |
| 829 | Move muzzle tracking and impact retirement into native effects. |
| 830 | Move peer admission, snapshot binding, schema and navigation completion into Rust. |
| 831 | Move bot enemy selection, pickup planning, floor sync and loadout queries into Rust. |
| 832 | Move watched launchers, rounds, drums and reload props into Rust. |
| 833 | Move navigation note polling, link planning and view wall checks into Rust. |
| 834 | Keep bot trick state, wall probing, policy inference and timing in Rust. |
| 835 | Move network entity lifecycle, behaviour declarations and encoding into Rust. |
| 836 | Resolve weapon mounts, bash damage, mutant launches and crowd actions in Rust. |
| 837 | Use native avoidance and movement filtering in Zombie Zone. |
| 838 | Handle avatar actions, loadout egress and command retries in Rust. |
| 839 | Prepare Fatal Contact shot surfaces, seats, damage and guard rows in Rust. |
| 840 | Share native menu, console, chat and pointer input gates across games. |
| 841 | Route map layer and workbench packets through native queues. |
| 842 | Dispatch shot groups, materials and limb hits in Rust. |
| 843 | Drive possessed zombies, pin attacks and spectator release in Rust. |
| 844 | Drain match respawns and select spawn points in Rust. |
| 845 | Route stock attachment art and pack equip callbacks in Rust. |
| 846 | Route Zombie Zone possession and killcam views and Fatal Contact signon in Rust. |
| 847 | Use native drop blast traces and Zombie Zone replay poses. |
| 848 | Cut and send kill views, release held respawns and restore Fatal Contact player state in Rust. |
| 849 | Encode native knife and weapon pack mirrors on Fatal Contact MORE events. |
| 850 | Dress stock weapon sockets and attachment models in Rust. |
| 851 | Drive zombie death poses and blood trails in Rust. |
| 852 | Switch modern weapon models, grips and reload state in Rust. |
| 853 | Route zombie audio and fade updates and Fatal Contact peer and monster events in Rust. |
| 854 | Read stock fitting reports and Zombie Zone shot classes natively. |
| 855 | Place held Zombie Zone weapons and support hands in Rust. |
| 856 | Select Fatal Contact spawn sites, bind sight rays and grant protection natively. |
| 857 | Place defibrillator and box hands and resolve nearby charges in Rust. |
| 858 | Handle Fatal Contact world state, toys, panes and prop packets in Rust. |
| 859 | Update Zombie Zone scope, crosshair and underwater effects in Rust. |
| 860 | Declare native movement, health, weapon, NPC, toy and vehicle replication layouts. |
| 861 | Give Fatal Contact weapons, armour, gear and bot kits in Rust. |
| 862 | Port flag throws, drop interactions, trace geometry and floor models. |
| 863 | Resolve remote hulls, shot views and crouch in Rust. |
| 864 | Sample killcams, refresh layout masks and update horde routes in Rust. |
| 865 | Restore player classes, roster status, spectator state and local camera on spawn. |
| 866 | Handle host console, weather and disaster packets in Rust. |
| 867 | Handle effect expiry, protection revocation, horde noise and projectile launches in Rust. |
| 868 | Apply Zombie Zone breakage, barricade, equipment and loot packets natively. |
| 869 | Use native weapon traits, bullet mirrors, tracer connections and glass masks. |
| 870 | Build Zombie Zone status, kit, team and round clock text in Rust. |
| 871 | Receive Fatal Contact rules, attachments, projectiles, objectives and map updates in Rust. |
| 872 | Drive matchmaking search, friend presence and achievement reporting clocks in Rust. |
| 873 | Update Zombie Zone weapon, health and stamina HUD in Rust. |
| 874 | Share the native model cache with Zombie Zone weapon previews. |
| 875 | Route console input, panel motion, profiler windows and tick stamps natively. |
| 876 | Queue and capture Zombie Zone weapon thumbnails natively. |
| 877 | Handle sky arrivals, meteor audio and spark effects in Rust. |
| 878 | Resolve mounted Zombie Zone weapon preview scripts. |
| 879 | Move save clocks, cloud update checks, telemetry, buy windows and issuer socket polling to Rust. |
| 880 | Drive weapon previews, sight measurements and Zee warm queues in Rust. |
| 881 | Expose native animation state, playback and locomotion entry points. |
| 882 | Run body fire, electrical effects, lamp budgets and worn sounds natively. |
| 883 | Serve DQP and A2S queries over UDP, shared ports and WebSocket in Rust. |
| 884 | Refresh Zombie Zone trading offers and inventory requirements in Rust. |
| 885 | Drive Zombie Zone camera, flinch, input and damage gates in Rust. |
| 886 | Route peer sessions, membership, host migration and loopback messages in Rust. |
| 887 | Draw native HUD stat bars, ammunition, hit markers, damage numbers, mode indicators and scores. |
| 888 | Handle modern weapon models, zombie movement and bot weapon checks in Rust. |
| 889 | Resolve Zombie Zone drop selection and weighted overrides natively. |
| 890 | Build native magazine, pistol and optic components for modern weapons. |
| 891 | Adjust Zombie Zone damage, team reflection, immunity and box effects natively. |
| 892 | Draw vitals, loadout slots, touch controls, status lines and key prompts in Rust. |
| 893 | Drive arm modes, grips and skeleton reads in Rust. |
| 894 | Handle zombie limb damage, kills, caps and hit zones in Rust. |
| 895 | Cache zombie skeleton geometry and bind native weapon exporters and seats. |
| 896 | Handle Zombie Zone weapon pickup, throws and ground shot state in Rust. |
| 897 | Route UDP, admission, server RPCs, heartbeat, scoreboard pages and chat through Rust. |
| 898 | Resolve spread, loan recall, inventory clearing and fitted weapon behaviour in Rust. |
| 899 | Resolve Zombie Zone defibrillation, healing, deployment and weapon transitions in Rust. |
| 900 | Apply Fatal Contact mode loadouts and gun game credit in Rust. |
| 901 | Draw native team strips, portraits, kill feeds, medal badges and lock HUD. |
| 902 | Resolve Zombie Zone shoves, pins, fatigue and rescues in Rust. |
| 903 | Move server chat filtering, event bus delivery, notices and cvar replication to Rust. |
| 904 | Validate and complete Zombie Zone held uses, revives, loot and medkits in Rust. |
| 905 | Draw and lay out the radar, map mesh, kill popups and point labels in Rust. |
| 906 | Repair Zombie Zone barricades and probe survivor clearance in Rust. |
| 907 | Dispatch Wipeout packets, voice and toy mirrors in Rust. |
| 908 | Resolve Zombie Zone loot, supplies, backpacks and pickup limits in Rust. |
| 909 | Resolve Fatal Contact death drops, grenades, scatter placement and pickup deadlines in Rust. |
| 910 | Handle Zombie Zone supply transfers, reach and downed targets in Rust. |
| 911 | Draw native weapon scopes, lens shading, reticles, thermal projection and fire mode labels. |
| 912 | Route Wipeout requests, events, world signals and weapon packets in Rust. |
| 913 | Move Hungario match and piece snapshot delivery to Rust. |
| 914 | Move weapon spawners, trader stock and shelf pricing to Rust. |
| 915 | Share native death reactions, body rewinds, severing and ragdoll rules. |
| 916 | Run server vote scheduling, notice expiration and replay clocks in Rust. |
| 917 | Resolve kill rewards, health, armour and effect stacking in Rust. |
| 918 | Use native profile discovery, tier precedence and platform admission. |
| 919 | Schedule radio playback, queue and HTTP polling in Rust. |
| 920 | Schedule Fatal Contact respawns, warmup delays and team waits in Rust. |
| 921 | Apply native spawner caps, restock and loot prices in Zombie Zone. |
| 922 | Apply damage flinch, secondary motion and remote impacts in Rust. |
| 923 | Attach missing trail emitters, cache ribbon textures and draw flat strips in Rust. |
| 924 | Apply native Fatal Contact hurt speech, directional sway, armour and ammo pickups. |
| 925 | Move security event windows, exemptions, ledger and actions into Rust. |
| 926 | Run Zombie Zone crate fuses, settling and motion events in Rust. |
| 927 | Resolve slide events, reach, ground names and first-use footstep sounds in Rust. |
| 928 | Resolve Zombie Zone box actions, weighted drops and progression in Rust. |
| 929 | Select ambience beds, schedule mood transitions and play timed one shots in Rust. |
| 930 | Route local damage, wall jumps, flinch and death feedback in Rust. |
| 931 | Activate and expire Zombie Zone box effects and audio in Rust. |
| 932 | Resolve moderation, voice mutes, admission and shared cache in Rust. |
| 933 | Keep player footsteps, slide probes, surf bindings and controller changes in Rust. |
| 934 | Resolve Zombie Zone sentries, flashbangs, plague and movement effects in Rust. |
| 935 | Move session queries, adverts and RCON packet framing into Rust. |
| 936 | Handle killview clip playback, camera handover and cancellation in Rust. |
| 937 | Resolve sprite sheets, profile overrides, atlas crops and flat icons in Rust. |
| 938 | Apply Zombie Zone bomb timing, fire patches and rescue scatter in Rust. |
| 939 | Resolve network cluster visibility and command layouts in Rust. |
| 940 | Read typed settings, clamps and first-person body preferences in Rust. |
| 941 | Resolve Zombie Zone supply, rescue, horde and ambush box reactions in Rust. |
| 942 | Apply native snapshot deltas, latency cvars and clock thresholds. |
| 943 | Record final killcam, resolve replay poses and muzzle data in Rust. |
| 944 | Resolve Zombie Zone class gear, slot selection and defibrillator grants in Rust. |
| 945 | Equip and restore replay weapons and attachments in Rust. |
| 946 | Run native network interest strategies, linger, scoring and thinning. |
| 947 | Own menu input, pointer state, overlay gates and scoreboard refresh in Rust. |
| 948 | Update grouped scoreboard rows, team headers and formatted cells in Rust. |
| 949 | Resolve replay event, shot sequence and body restoration in Rust. |
| 950 | Move Zombie Zone shop reach, purchases, prices and replication into Rust. |
| 951 | Draw held and first-person weapon sprites and sync protection and beacon state in Rust. |
| 952 | Route killcam capture, body poses and draw batches through Rust. |
| 953 | Move Zombie Zone grip, downed hands and placement gates into Rust. |
| 954 | Select Fatal Contact gear sounds and bind weapon and armour changes in Rust. |
| 955 | Resolve killcam fallback bodies, pose caching and recoil marks in Rust. |
| 956 | Route game chat, moderation, history and rate-limited commands in Rust. |
| 957 | Apply Zombie Zone world loot mirrors, labels and pickup sounds in Rust. |
| 958 | Resolve replay eye and sample fallbacks, history sizing and solo clips in Rust. |
| 959 | Move replay fallback body placement and animation timing to Rust. |
| 960 | Handle local and network kill reactions, ragdolls and death audio in Rust. |
| 961 | Move Zombie Zone weapon grants, ammo, loadouts and sentry events into Rust. |
| 962 | Handle Zombie Zone projectile, landing, bounce, beam and blast callbacks in Rust. |
| 963 | Handle kill feed rows, team colours, streak counters and death text in Rust. |
| 964 | Handle chat policy, backlog, mute, window and arena submission in Rust. |
| 965 | Deliver awards, medals, streaks and announcer cues in Rust. |
| 966 | Handle Zombie Zone persistent hazards, bomb, lightning and pool visuals in Rust. |
| 967 | Prepare bot pickup columns, cache weapon ratings and bind native world routes and ladders. |
| 968 | Move stomp, grenade effects, blind duration and cloud lifetimes into Rust. |
| 969 | Handle Zombie Zone pin and release, tongue meshes, cameras and HUD shouts in Rust. |
| 970 | Handle address and identity admission, ban expiry, peer registration and server sessions in Rust. |
| 971 | Move Fatal Contact body break, fall, replay and respawn dispatch into Rust. |
| 972 | Move server bot quotas, descriptor lookup and tick tiers into Rust. |
| 973 | Move Zombie Zone event notices, killcam moments, chest and toast playback into Rust. |
| 974 | Run bot navigation edge slices, ladder and platform joins, ride resolution and map synchronization in Rust. |
| 975 | Move ragdoll prop cleanup, seeded piece selection and break launch into Rust. |
| 976 | Move deployment loading frames, media polling, menu and avatar drawing into Rust. |
| 977 | Move Zombie Zone NPC presence, voice, corpse handoff and falls into Rust. |
| 978 | Advance Fatal Contact bot navigation joins per frame and select deterministic roam points in Rust. |
| 979 | Handle Zombie Zone damage signals, blood, directional HUD and shove events in Rust. |
| 980 | Bake ragdoll skin arrays and construct limb and stump meshes in Rust. |
| 981 | Bind native bot marks, wall and waypoint probes, pickup state and phase accounting. |
| 982 | Move server command queues, session retries, spawn and teardown handling into Rust. |
| 983 | Handle ragdoll caps, spawning, shot impulses, wake and expiry in Rust. |
| 984 | Move Zombie Zone carry serialization, loadouts, overweight drops and dirty signals into Rust. |
| 985 | Resolve nearest knife body part and ragdoll role groups in Rust. |
| 986 | Trace bot wall probes, glass and flat-world rays and dropped weapon impulses directly in Rust. |
| 987 | Move packet batch assembly, custom registry readers and typed decoded arrays into Rust. |
| 988 | Share the native world trace for bullets, flags, vehicle blasts and weapon drop observers. |
| 989 | Move ragdoll death builds, airborne reactions and rigid body copies into Rust. |
| 990 | Share native toy declarations and body mirror wiring across games. |
| 991 | Copy ragdoll skeletons, attach stumps and classify limbs in Rust. |
| 992 | Move demo admission, sampling, episode queues and Fatal Contact hit and ride recording into Rust. |
| 993 | Move Zombie Zone trader redraw, selection, sale and input events into Rust. |
| 994 | Assemble ragdoll sample clouds, body masses, bounds and offsets in Rust. |
| 995 | Share native body and NPC layouts, mirror registration and weapon watching. |
| 996 | Construct ragdoll joints, brakes and pose links in Rust. |
| 997 | Handle NPC limb severing, signals and late join stumps in Rust. |
| 998 | Run surf ride quantization, pilot commands and budgeted verification in Rust. |
| 999 | Handle airborne momentum, impulses and topple startup in Rust. |
| 1000 | Choose weighted roam points and surf landing floors directly in Rust. |
| 1001 | Move registry sealing, network clocks and Hungario reliable routing and field packets into Rust. |
| 1002 | Move ragdoll contacts, landing, plank release and interpolation to Rust. |
| 1003 | Sample native ragdoll drive clips and configure joint limits and topple modes. |
| 1004 | Move NPC clipping, skinning, blood and gib reuse into Rust. |
| 1005 | Move bot hearing, hit reactions, ride resets and live ballistics lead updates into Rust. |
| 1006 | Handle team glow, stencil passes, mesh traversal and death refresh in Rust. |
| 1007 | Route Zombie Zone death and ragdoll dispatch through Rust. |
| 1008 | Move first-person body cuts, restoration and respawn visibility into Rust. |
| 1009 | Create and pulse spawn markers, beacons and replay visibility in Rust. |
| 1010 | Handle arena joins, mirrored owners, inventory, timers and events in Rust. |
| 1011 | Move Zombie Zone sound cues, music stems, mixer ducking and fades into Rust. |
| 1012 | Build camera probes and body motion and assign fore-end support in Rust. |
| 1013 | Measure frame phases, sample network traffic and draw the net stat overlay in Rust. |
| 1014 | Move Zombie Zone camera placement, spectator controls, hands and flinches into Rust. |
| 1015 | Bind gloves, repair weights and fit arms to the grip in Rust. |
| 1016 | Deliver arena world, hunter, prop and toy state through native network routes. |
| 1017 | Route shared chat and reliable game delivery through Rust. |
| 1018 | Handle Zombie Zone gear swaps, drop requests and moved keys in Rust. |
| 1019 | Move scoreboard cursor, stat columns, toast timing and switch drawing into Rust. |
| 1020 | Use Rust for Zombie Zone fitting persistence and inventory assignments. |
| 1021 | Handle team refresh, keyboard and gamepad navigation and loadout drafts in Rust. |
| 1022 | Encode inventory requests and dispatch Zombie Zone gear changes natively. |
| 1023 | Handle reached signals, grip and support magazine state natively. |
| 1024 | Select live sleeve and camo styles and replay grips in Rust. |
| 1025 | Move AirDrift map transfer, spectator and checkpoint delivery and Playlot inventory and roster into Rust. |
| 1026 | Draw inventory and handle item dragging and actions in Rust. |
| 1027 | Share native toy and door queries, player use checks and door poses between Hide and Seek and Murder Mystery. |
| 1028 | Validate weapon fittings and synchronize Zombie Zone inventory natively. |
| 1029 | Construct and bind Zombie Zone view arms and grips natively. |
| 1030 | Handle Playlot tool requests, spending, weapon and ride switches natively. |
| 1031 | Drive HUD crosshairs, meters, feeds, damage numbers and minimap in Rust. |
| 1032 | Build view arms and select skeletons through Rust. |
| 1033 | Handle binding capture, keypad, slider and toggle input and painting in Rust. |
| 1034 | Route Hungario roster, avatar and loadout updates through Rust. |
| 1035 | Move arm mesh stripping, sleeve taper and girth into native build logic. |
| 1036 | Resolve movement modifiers, bot routes and match activity directly in Rust. |
| 1037 | Mirror arm geometry and cache palm and sleeve measurements in Rust. |
| 1038 | Move Hungario world adoption, spawn, removal and growth events into Rust. |
| 1039 | Track world geometry, adjust prop visibility and update camera quality in Rust. |
| 1040 | Weld arm UVs, average skin weights and close shoulder caps in Rust. |
| 1041 | Render weapon loadout images and handle model requests in Rust. |
| 1042 | Handle mobile input, gyro, autofire and touch HUD drawing in Rust. |
| 1043 | Mirror touch labels, resolve ray targets and handle motion sensors in Rust. |
| 1044 | Handle Hungario split, impact, feeding and field placement natively. |
| 1045 | Build view hand skeletons and procedural finger fallback in Rust. |
| 1046 | Stage killcam arms and mount replay hands natively. |
| 1047 | Filter starts, re-place players and resolve object loot and ladders in Rust. |
| 1048 | Warm killcam weapons and replace staged rigs in Rust. |
| 1049 | Move Hungario hunters, hazards, monsters, pieces and projectiles to Rust. |
| 1050 | Handle attachment input, camera framing, model tracking and studio drawing in Rust. |
| 1051 | Resolve live and replay arm tuning and weapon grip overrides in Rust. |
| 1052 | Resolve Zombie Zone team threat, occlusion and fallback vision in Rust. |
| 1053 | Stage view weapons and transfer shared caches natively. |
| 1054 | Aim, fire and reload vehicle mounts through Rust. |
| 1055 | Choose classes and skins and update sprint and slide tuning in Rust. |
| 1056 | Handle Hungario player services, death, chat and client cues in Rust. |
| 1057 | Apply concussion, blast cover and weapon sway directly in Rust. |
| 1058 | Admit riders, check exits, transfer seats and send driver commands in Rust. |
| 1059 | Attach and release the death camera and resolve body break and drop timing natively. |
| 1060 | Apply body constraints, collision exclusions and water rules in Rust. |
| 1061 | Declare player, match and piece wire rows in Rust. |
| 1062 | Drive spectator and respawn death camera pose and head restoration natively. |
| 1063 | Move hull damage, deferred removal, evacuation and wreck cleanup into Rust. |
| 1064 | Read floor weapon counts and apply Zee clip depth directly. |
| 1065 | Resolve held uses, friendly fire, turret and prop sight natively. |
| 1066 | Decode arena packets and register requests and movement rows through Rust. |
| 1067 | Resolve vehicle gunfire, shell launches and wreck casualties in Rust. |
| 1068 | Apply round protection, freeze modifiers and trace bindings directly in Rust. |
| 1069 | Settle counter receipts, session holds, schema and tracker signals natively. |
| 1070 | Set up and release killcam views, weapon selection and recoil in Rust. |
| 1071 | Call native command, spacing, bot and snapshot batches directly from the server tick. |
| 1072 | Resolve killcam appearance and team colours through live avatar state. |
| 1073 | Move stat feeds, achievement progress and session flush into native code. |
| 1074 | Prepare killcam players and spare rigs in Rust. |
| 1075 | Handle hand debugging, arsenal updates, ragdoll pose and death clip sampling natively. |
| 1076 | Own Prop Hunt admission, round, disguise and weapon packets in Rust. |
| 1077 | Build zombie models, palettes and rest poses in Rust. |
| 1078 | Decide roster admission from native player, controller and health hooks. |
| 1079 | Drive held-arm attachments, grip and depth for Prop Hunt and Zombie Zone. |
| 1080 | Select native motor rows and open one-player lanes in Rust. |
| 1081 | Handle Prop Hunt requests, disguise, room changes and taunts natively. |
| 1082 | Port zombie clip turns, skinned mesh cuts, gear and bone mounts. |
| 1083 | Build net pull tables, fitting codes and match clocks natively. |
| 1084 | Build riot props and cache pack views natively. |
| 1085 | Move Prop Hunt correction, aiming, scope, impact and view feedback into Rust. |
| 1086 | Handle Hide and Seek map transfers, joins, doors and toy registration natively. |
| 1087 | Advance Prop Hunt effects, roof, listener and beams in Rust. |
| 1088 | Build volume filters, ladder and water rules and jail exits in Rust. |
| 1089 | Build and restore NPC cut meshes, wounds and trails natively. |
| 1090 | Move Prop Hunt gun grants, pickup, selection and rig hearing into Rust. |
| 1091 | Run taunts, bot hearing and flashlight changes in shared native round controls. |
| 1092 | Create roster passes and check jail button timing directly in Rust. |
| 1093 | Move Murder Mystery role, admission, gun, map and toy packets into Rust. |
| 1094 | Move native session, watchdog, launch cover and start menu input out of script. |
| 1095 | Move Prop Hunt projectiles, blasts, charges and weapon steps into Rust. |
| 1096 | Run HUD layout picking, dragging, drawing and save signals in Rust. |
| 1097 | Handle Deathrun bridge ticks, admission, course, voice and toy mirrors in Rust. |
| 1098 | Animate map picker and matchmaking indicators natively. |
| 1099 | Move Prop Hunt furniture hits, collision, visibility and debris to native code. |
| 1100 | Route zombie sight, limb setup, survivor view and equipment mirrors natively. |
| 1101 | Run arena weapon drops, throws and pickups natively for Deathrun and Prop Hunt. |
| 1102 | Handle Zombie Zone map maker startup and input in Rust. |
| 1103 | Move cover timing, busy indicators, settling and warm-up callbacks into Rust. |
| 1104 | Move frame and physics timeline capture to native callbacks. |
| 1105 | Route menu input, pointer holds, inventory and shop prompts through Rust. |
| 1106 | Route Prop Hunt death, health, scoring and drops through Rust. |
| 1107 | Use the native worn ribbon for preview geometry and drawing. |
| 1108 | Use native overlay lifecycle, browser cooldown and keyboard actions. |
| 1109 | Port nav and spawn editor input, ray picking and marker fading. |
| 1110 | Move vehicle HUD, Airdrift inputs and replay crosshairs into Rust. |
| 1111 | Draw, scale and animate Hungario riders natively. |
| 1112 | Move server browser polling, packet handling and screen refresh into Rust. |
| 1113 | Handle Playlot spawn search and profiler dismissal in native input callbacks. |
| 1114 | Move ballot, feed, chat and form rendering into Rust. |
| 1115 | Project, place and declutter spawn labels in native code. |
| 1116 | Move browser ranking, filtering and listing validation to native code. |
| 1117 | Schedule procedural generation steps and frame budgets natively. |
| 1118 | Draw native pack previews from the shared menu. |
| 1119 | Render timer cards, split progress and zone guides natively. |
| 1120 | Move inventory drag and drop and cell drawing to Rust. |
| 1121 | Use native named random streams, sequential draws, weighted choices and geometry. |
| 1122 | Route hosted solo controls and replies in native code. |
| 1123 | Move bounded FIFO queues and telemetry batch extraction to Rust. |
| 1124 | Handle zone editor camera, aim, previews and outlines natively. |
| 1125 | Resolve and cache node references directly from native map visibility. |
| 1126 | Handle native inventory ordering, item slots and bag acknowledgement. |
| 1127 | Move remote workbench request handling and map permissions into Rust. |
| 1128 | Move Prop Hunt killcam, ragdolls and death effects into Rust. |
| 1129 | Everything the GDScript port took over is now called inside the library. Gone, with no caller left in the family: the classes `GSSimHullSweep` and `GSSimPlaylotFlight`; `GSSimAirdriftCrew.pick_up`, `GSSimAirdriftTails.add`, `GSSimBotMind.think_ask`, `tricks_count`, `unstick_take`, `life_forget`, `life_body_out`, `sense_taken`, `sense_seen`, `memory_take`, `GSSimDeathrunDraw.present_beacon`, `drawn_position`, `GSSimFcClientBits.fire`, `GSSimOwnView.scale_hidden`, `GSSimFigureTicks.replayed`, `GSSimSurfHooks.run`, `advance_for_latency`, `turn`, `GSSimWeaponUse.ready_hitscan`, `shown_hitscan`, `GSSimMapPlaces.ladder_touched`, `GSSimFpsBody.runs_after_wall_jump`, `has_edge_friction`, `has_swim`, `has_ladder`, `has_glide`, `GSSimNpcAiTree.load`, `tick`, `clear`, `GSSimNpcDirector.choose_for`, `GSSimPaneSweep.set_panes`, `pane_count`, `GSSimPlaylot.near_bodies`, `near_nodes`, `GSSimPlaylotCrowd.first_within`, `GSSimProcgen.smooth`, `walkable`, `seal`, `GSSimFrameLog.average_before`, `last_columns`, `GSSimReplayGlue.taken`, `GSSimShotFrame.props`, `GSSimSynth.fill`, `GSSimVehicleCraft.tick`, `GSSimVehicleDriver.step`, `GSSimZzOnlookers.others`. OLDEST rises to 1129. |
| 1130 | Add `GSSimStatRules`, `GSSimListRules`, `GSSimClipPose`, `GSSimDeathList` and `GSSimHttpServer.close_connections` for gs-stats, gs-team, gs-core, gs-player and gs-player-char. Vote counting (`GSSimVoteTick.decide` and friends), team balance (`GSSimMatchTick.balance_sides` and friends), `GSSimPropsRuntime.refusal`, achievement lists, point sums and save batch (`GSSimAchievementTrackerNode`), and `GSSimUnlockSend`. |
