class_name GSSim
extends RefCounted

## Which GameSpice Sim modules are loaded. Nothing here needs the native library: on the web, or with
## no library installed, every answer is "absent" and callers keep their script path.

# No log channel: it only answers questions.

## Module name to the native class it registers.
const MODULES := {
	&"bots": &"GSSimBotSenses",
	&"snapshot": &"GSSimSnapshotCodec",
	&"interp": &"GSSimInterpolator",
	&"motor": &"GSSimFpsBody",
	&"arms": &"GSSimViewArms",
	&"view_hand": &"GSSimViewHand",
	&"audio": &"GSSimAudioSteps",
	&"voice": &"GSSimVoice",
	&"ragdoll": &"GSSimRagdollPose",
	&"killview": &"GSSimKillViewTrack",
	&"killview_batch": &"GSSimKillViewBatch",
	&"crowd": &"GSSimCrowdGrid",
	&"crowd_step": &"GSSimCrowdStep",
	&"weapon": &"GSSimWeaponSpread",
	&"weapon_idle": &"GSSimWeaponIdleBatch",
	&"weapon_lanes": &"GSSimWeaponLanes",
	&"senses": &"GSSimSenses",
	&"zombie": &"GSSimZombieBrains",
	&"doors": &"GSSimDoorReach",
	&"grid2d": &"GSSimGrid2D",
	&"witches": &"GSSimWitches",
	&"doubt": &"GSSimPropDoubt",
	&"seek": &"GSSimHunterSeek",
	&"body_sight": &"GSSimBodySight",
	&"hazards": &"GSSimHazards",
	&"road": &"GSSimRoad",
	&"sight": &"GSSimSightRay",
	&"pvs": &"GSSimPvs",
	&"map_vis": &"GSSimMapVis",
	&"route": &"GSSimRouteBots",
	&"crc": &"GSSimCrc",
	&"rank": &"GSSimScoreRank",
	&"interest": &"GSSimInterestGrid",
	&"trace": &"GSSimFlatTrace",
	&"players": &"GSSimPlayerPost",
	&"server_tick": &"GSSimServerTick",
	&"player_state": &"GSSimPlayerState",
	&"present": &"GSSimPresentLod",
	&"predict": &"GSSimPredictor",
	&"remote_render": &"GSSimRemoteRender",
	&"world_hold": &"GSSimWorldHold",
	&"pose": &"GSSimPoseBlend",
	&"clips": &"GSSimClipPlayer",
	&"timer": &"GSSimTimer",
	&"navjoin": &"GSSimNavJoin",
	&"navpoly": &"GSSimNavPoly",
	&"navbuild": &"GSSimNavBuild",
	&"navline": &"GSSimNavLine",
	&"navpoints": &"GSSimNavPoints",
	&"navsearch": &"GSSimNavSearch",
	&"npc_ai_senses": &"GSSimNpcAiSenses",
	&"npc_ai_avoid": &"GSSimNpcAiAvoid",
	&"npc_ai_tree": &"GSSimNpcAiTree",
	&"figure": &"GSSimLegs",
	&"figure_steps": &"GSSimFigureSteps",
	&"finger_ease": &"GSSimFingerEase",
	&"carry_state": &"GSSimCarryState",
	&"skin_mesh": &"GSSimSkinMesh",
	&"support_hand": &"GSSimSupportHand",
	&"figure_rig": &"GSSimFigureRig",
	&"camera_crowd": &"GSSimCameraCrowd",
	&"figure_overlay": &"GSSimFigureOverlay",
	&"figure_mind": &"GSSimFigureMind",
	&"figure_ticks": &"GSSimFigureTicks",
	&"net_bits": &"GSSimNetBits",
	&"input_read": &"GSSimInputRead",
	&"net_pack": &"GSSimFpsNetPack",
	&"weapon_net": &"GSSimFpsWeaponNet",
	&"net_pull_batch": &"GSSimFpsNetPullBatch",
	&"threat": &"GSSimBotThreat",
	&"spawn": &"GSSimSpawnPick",
	&"drop_rays": &"GSSimDropRays",
	&"drop_clock": &"GSSimDropClock",
	&"flash_crowd": &"GSSimFlashCrowd",
	&"map_trail": &"GSSimMapTrail",
	&"tracers": &"GSSimTracers",
	&"knife_trail": &"GSSimKnifeTrail",
	&"worn_trail": &"GSSimWornTrail",
	&"mesh_cut": &"GSSimMeshCut",
	&"toy_knocks": &"GSSimToyKnocks",
	&"toy_push": &"GSSimToyPush",
	&"flights": &"GSSimFlights",
	&"view_roster": &"GSSimViewRoster",
	&"drop_rows": &"GSSimDropRows",
	&"body_place": &"GSSimBodyPlace",
	&"npc_steer": &"GSSimNpcSteer",
	&"contacts": &"GSSimBotContacts",
	&"volumes": &"GSSimVolumes",
	&"zones": &"GSSimZones",
	&"course_legs": &"GSSimCourseLegs",
	&"course_zones": &"GSSimCourseZones",
	&"hull_volumes": &"GSSimHullVolumes",
	&"traps": &"GSSimTraps",
	&"hunger": &"GSSimHunger",
	&"playlot": &"GSSimPlaylot",
	&"buses": &"GSSimBuses",
	&"movers": &"GSSimMovers",
	&"panes": &"GSSimPaneSweep",
	&"unlag": &"GSSimUnlagRing",
	&"events": &"GSSimTickEvents",
	&"shots": &"GSSimShots",
	&"stat_tally": &"GSSimStatTally",
	&"shot_tally": &"GSSimShotTally",
	&"trace_mirror": &"GSSimTraceMirror",
	&"bot_coast": &"GSSimBotCoast",
	&"bot_schedule": &"GSSimBotSchedule",
	&"bot_table": &"GSSimBotTable",
	&"calls": &"GSSimCalls",
}


## Whether module [param module] (a key of [constant MODULES]) is loaded.
static func has(module: StringName) -> bool:
	var cls: StringName = MODULES.get(module, &"")
	return cls != &"" and ClassDB.class_exists(cls)


## The loaded modules' names.
static func loaded() -> Array[StringName]:
	var out: Array[StringName] = []
	for m: StringName in MODULES:
		if has(m):
			out.append(m)
	return out
