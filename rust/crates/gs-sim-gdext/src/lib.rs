//! The GDExtension: thin engine bindings over the pure crates, one cargo feature per module.

use godot::prelude::*;

#[cfg(feature = "present")]
mod aim_sway;
#[cfg(feature = "figure")]
mod air_pose;
#[cfg(feature = "airdrift")]
mod airdrift_port;
#[cfg(feature = "audio")]
mod ambience;
mod anim_driver;
#[cfg(feature = "figure")]
mod animation;
mod anticheat;
#[cfg_attr(not(feature = "arms"), allow(dead_code))]
mod any_dict;
mod armed_turn;
#[cfg(feature = "arms")]
mod arms;
#[cfg(feature = "arms")]
mod arms_hands;
#[cfg(feature = "arms")]
mod arms_pass;
mod arms_sleeve;
#[cfg(feature = "arms")]
mod arms_tick;
#[cfg(feature = "rank")]
mod assists;
#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "audio")]
mod audio_desk;
mod audio_ear;
#[cfg(feature = "audio")]
mod audio_frame;
#[cfg(feature = "audio")]
mod audio_nodes;
#[cfg(feature = "audio")]
mod audio_passes;
mod audio_snow_steps;
mod audio_steps_play;
mod avatar_actions;
#[cfg(feature = "present")]
mod barrel_smoke;
#[cfg(feature = "motor")]
mod batch;
mod body_mirror;
#[cfg(feature = "motor")]
mod body_place;
#[cfg(feature = "figure")]
mod body_poses;
#[cfg(feature = "seek")]
mod body_sight;
#[cfg(feature = "killview")]
mod body_turns;
mod bot_contact_table;
#[cfg(feature = "brain")]
mod bot_drops;
#[cfg(feature = "brain")]
mod bot_finish;
#[cfg(feature = "brain")]
mod bot_jobs;
#[cfg(feature = "bots")]
mod bot_mlp;
mod bot_ready;
#[cfg(all(feature = "motor", feature = "coast"))]
mod bot_recoil;
mod bot_rows;
mod bot_run;
#[cfg(feature = "coast")]
mod bot_schedule;
mod bot_seats;
#[cfg(feature = "brain")]
mod bot_settle;
#[cfg(all(feature = "motor", feature = "crowd"))]
mod bot_spacing;
#[cfg(feature = "coast")]
mod bot_table;
#[cfg(feature = "seek")]
mod bot_walk;
#[cfg(feature = "bots")]
mod bots;
#[cfg(feature = "brain")]
mod brain;
#[cfg(feature = "brain")]
mod brain_calm;
#[cfg(feature = "brain")]
mod brain_fetch;
#[cfg(feature = "brain")]
mod brain_fight;
#[cfg(feature = "brain")]
mod brain_goal;
#[cfg(feature = "brain")]
mod brain_recall;
#[cfg(feature = "brain")]
mod brain_roam;
#[cfg(feature = "brain")]
mod brain_sense;
mod brain_solver;
#[cfg(feature = "brain")]
mod brain_style;
#[cfg(feature = "brain")]
mod brain_think;
#[cfg(feature = "brain")]
mod brain_walk;
#[cfg(feature = "weapon")]
mod bullet_flight;
#[cfg(feature = "weapon")]
mod bullets;
#[cfg(feature = "buses")]
mod bus_roads;
#[cfg(feature = "buses")]
mod buses;
#[cfg(all(feature = "buses", feature = "vehicle", feature = "playlot"))]
mod buses_port;
mod calls;
#[cfg(feature = "present")]
mod camera_crowd;
mod camera_fade;
mod camera_probe;
mod camera_sweep;
#[cfg(feature = "figure")]
mod carry_state;
mod carry_words;
#[cfg(feature = "seek")]
mod catching;
mod cell;
#[cfg(feature = "clips")]
mod clip_batch;
#[cfg(feature = "clips")]
mod clips;
#[cfg(feature = "coast")]
mod coast;
#[cfg(feature = "coin_grab")]
mod coin_grab_port;
mod command_copy;
#[cfg(feature = "present")]
mod concussion;
#[cfg(feature = "contacts")]
mod contacts;
mod controller_turn;
#[cfg(feature = "decks")]
mod copter;
#[cfg(feature = "figure")]
mod crawl;
#[cfg(feature = "crc")]
mod crc;
#[cfg(feature = "creature")]
mod creature_pose;
#[cfg(feature = "crowd")]
mod crowd;
mod crowd_look;
#[cfg(feature = "crowd")]
mod crowd_step;
mod damage_gates;
#[cfg(feature = "timer")]
mod deadlines;
#[cfg(feature = "figure")]
mod death_eyes;
#[cfg(feature = "deathrun")]
mod deathrun;
#[cfg(feature = "deathrun")]
mod deathrun_port;
#[cfg(feature = "deathrun")]
mod deathrun_walk;
#[cfg(feature = "decks")]
mod decks;
mod delivery;
#[cfg(feature = "demo_take")]
mod demo_take;
#[cfg(feature = "npc_ai_senses")]
mod director_stress;
#[cfg(all(feature = "npc_director", feature = "npc_ai_senses", feature = "crowd"))]
mod director_tick;
mod director_waves;
#[cfg(feature = "disasters")]
mod disasters;
#[cfg(feature = "doors")]
mod door_state;
#[cfg(feature = "doors")]
mod doors;
#[cfg(feature = "doubt")]
mod doubt;
#[cfg(feature = "weapon")]
mod drop_clock;
#[cfg(feature = "weapon")]
mod drop_ground;
#[cfg(feature = "weapon")]
mod drop_rays;
mod drop_reach;
#[cfg(feature = "present")]
mod drop_rows;
#[cfg(feature = "spawn")]
mod drop_shots;
mod due_watch;
#[cfg(any(feature = "motor", feature = "players"))]
mod effects;
#[cfg(feature = "present")]
mod engine_notes;
#[cfg(feature = "events")]
mod events;
#[cfg(feature = "present")]
mod eye_beams;
#[cfg(feature = "present")]
mod eye_light;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod falls;
#[cfg(feature = "present")]
mod fatal_contact;
mod fc_announcer;
#[cfg(feature = "figure")]
mod fc_client;
#[cfg(any(
    feature = "net_bits",
    feature = "interp",
    feature = "net_history",
    feature = "predict",
    feature = "snapshot",
    feature = "present"
))]
#[allow(dead_code)]
mod fc_command;
#[cfg(all(
    feature = "figure",
    feature = "motor",
    feature = "present",
    feature = "world_hold"
))]
mod fc_hud;
#[cfg(feature = "motor")]
mod fc_lamp;
mod fc_near;
mod fc_process;
#[cfg(feature = "net_pull_batch")]
mod fc_prop_guns;
#[cfg(feature = "npc_ai_world")]
mod fc_rocket_noise;
#[cfg(feature = "motor")]
mod fc_server;
#[cfg(feature = "motor")]
mod fc_tick;
#[cfg(all(feature = "vehicle", feature = "figure"))]
mod fc_vehicles;
mod feed_cover;
#[cfg(feature = "figure")]
mod figure;
#[cfg(feature = "figure")]
mod figure_batch;
#[cfg(feature = "figure")]
mod figure_crowd;
mod figure_direct;
#[cfg(feature = "figure")]
mod figure_ease;
#[cfg(feature = "figure")]
mod figure_frame;
mod figure_held;
#[cfg(feature = "figure")]
mod figure_mind;
#[cfg(feature = "figure")]
mod figure_overlay;
#[cfg(feature = "figure")]
mod figure_own;
#[cfg(feature = "figure")]
mod figure_rig;
#[cfg(feature = "figure")]
mod figure_steps;
#[cfg(feature = "figure")]
mod figure_strike;
#[cfg(feature = "figure")]
mod figure_tick;
#[cfg(feature = "figure")]
mod figure_ticks;
#[cfg(feature = "figure")]
mod finger_ease;
#[cfg(feature = "weapon")]
mod fired_queue;
mod fitting_code;
#[cfg(all(feature = "spawn", feature = "objective"))]
mod flag_flight;
#[cfg(feature = "remote_render")]
mod flag_view;
mod flag_view_parts;
#[cfg(feature = "weapon")]
mod flare;
#[cfg(feature = "present")]
mod flash_crowd;
mod flash_petals;
mod flashlight;
#[cfg(feature = "trace")]
mod flat_trace;
mod flight_sweep;
mod flights;
mod form_input;
#[cfg(feature = "motor")]
#[path = "player_controller/bodies.rs"]
mod fps_bodies;
#[cfg(feature = "motor")]
mod fps_glue;
#[cfg(feature = "motor")]
mod fps_rows;
#[allow(dead_code)]
mod fps_state;
mod fps_style;
mod frame_charge;
mod fx_graphics;
mod fx_sweep;
mod fx_weather;
mod gait;
mod game_fit;
mod game_frame;
mod game_hud;
mod game_input;
mod gate_d;
#[cfg(feature = "rank")]
mod goals;
#[cfg(feature = "present")]
mod grenade_pin;
#[cfg(feature = "grid2d")]
mod grid2d;
#[cfg(feature = "audio")]
mod ground_names;
#[cfg(all(feature = "motor2d", feature = "grid2d"))]
mod gs_2d;
mod gs_bot;
#[cfg(any(
    feature = "interp",
    feature = "net_history",
    feature = "predict",
    feature = "snapshot"
))]
mod gs_client;
mod gs_combat;
#[cfg(feature = "net_history")]
mod gs_core;
mod gs_entity;
mod gs_fx;
mod gs_mobile;
mod gs_net;
#[cfg(feature = "senses")]
mod gs_npc;
mod gs_npc_ai;
#[cfg(feature = "objective")]
mod gs_objective;
mod gs_player;
mod gs_props;
mod gs_weapon;
#[cfg(all(feature = "arms", feature = "world_hold"))]
mod gun_spring;
#[cfg(feature = "world_hold")]
mod gun_wall;
#[cfg(feature = "hazards")]
mod hazards;
mod health_tag;
#[cfg(feature = "present")]
mod held_light;
mod held_slot;
#[cfg(all(feature = "deathrun", feature = "doors", feature = "crowd"))]
mod hide_seek_port;
mod hit_flinch;
#[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
mod horde_bodies;
mod hud_piece;
mod hud_views;
mod hud_widgets;
#[cfg(feature = "motor")]
mod hull_rows;
mod hull_step;
#[cfg(feature = "hull_view")]
mod hull_view;
#[cfg(feature = "motor")]
mod hulls;
#[cfg(feature = "hunger")]
mod hunger;
#[cfg(feature = "hunger")]
mod hunger_bot;
#[cfg(feature = "hunger")]
mod hunger_canvas;
mod hunger_fall;
#[cfg(feature = "hunger")]
mod hunger_level;
mod hurt_sway;
mod icon_sheet;
#[cfg(feature = "net_bits")]
mod input_batch;
mod input_gates;
#[cfg(feature = "net_bits")]
mod input_read;
#[cfg(feature = "net_bits")]
mod input_wire;
#[cfg(feature = "interest")]
mod interest;
#[cfg(feature = "interp")]
mod interp;
mod inventory_runtime;
#[cfg(feature = "present")]
mod kill_lens;
#[cfg(feature = "killview")]
mod killcam_clock;
#[cfg(all(
    feature = "figure",
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "pose"
))]
mod killcam_draw;
#[cfg(all(
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod killcam_fires;
#[cfg(all(
    feature = "figure",
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "pose"
))]
mod killcam_hold;
#[cfg(all(
    feature = "figure",
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "pose"
))]
mod killcam_poses;
#[cfg(all(
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod killcam_rows;
#[cfg(feature = "killview")]
mod killcam_stage;
#[cfg(feature = "killview")]
mod killview;
#[cfg(all(
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod killview_batch;
#[cfg(all(
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod killview_roster;
#[cfg(any(feature = "airdrift", feature = "motor", feature = "present"))]
#[cfg_attr(not(all(feature = "present", feature = "motor")), allow(dead_code))]
mod killview_wire;
#[cfg(all(feature = "weapon", feature = "present"))]
mod knives;
#[cfg(feature = "net_core")]
mod layer_watch;
mod link_rtt;
mod lit_world;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod living;
#[cfg(feature = "witches")]
mod lm_port;
#[cfg(feature = "motor")]
mod load_frames;
#[cfg(all(
    feature = "killview",
    feature = "world_hold",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod local_eye;
mod log_line;
#[cfg(feature = "pvs")]
mod map_vis;
#[cfg(feature = "present")]
mod mark_crowd;
#[cfg(feature = "weather")]
mod match_air;
#[cfg(feature = "match_state")]
mod match_state;
#[cfg(feature = "weather")]
mod match_weather;
mod menu;
#[cfg(any(feature = "present", feature = "vehicle"))]
mod mesh_bounds;
#[cfg(feature = "present")]
mod mesh_cut;
#[cfg(feature = "motor")]
mod motor;
#[cfg(feature = "motor2d")]
mod motor2d;
#[cfg(feature = "motor")]
mod motor_places;
#[cfg(feature = "motor")]
mod motor_row_body;
#[cfg(feature = "motor")]
mod motor_state;
mod movement_modifiers;
#[cfg(all(feature = "brain", feature = "doors", feature = "crowd"))]
mod murder;
mod names;
#[cfg(feature = "navbuild")]
mod navbuild;
#[cfg(feature = "navbuild")]
mod navedit;
#[cfg(feature = "navjoin")]
mod navjoin;
#[cfg(feature = "navbuild")]
mod navlabels;
#[cfg(feature = "navbuild")]
mod navline;
#[cfg(feature = "navbuild")]
mod navpoints;
#[cfg(feature = "navpoly")]
mod navpoly;
#[cfg(feature = "navroute")]
mod navroute;
#[cfg(feature = "navbuild")]
mod navsearch;
#[cfg(feature = "net_core")]
mod net_bits;
#[cfg(feature = "net_core")]
mod net_clock;
#[cfg(feature = "net_core")]
mod net_clock_frame;
#[cfg(feature = "net_core")]
mod net_core;
#[cfg(feature = "net_core")]
mod net_frame;
#[cfg(feature = "net_core")]
mod net_glue;
#[cfg(feature = "net_history")]
mod net_history;
#[cfg(feature = "net_core")]
mod net_interest;
#[cfg(feature = "net_core")]
mod net_latency;
#[cfg(feature = "net_pack")]
mod net_pack;
#[cfg(feature = "net_core")]
mod net_packets;
#[cfg(feature = "net_pull_batch")]
mod net_pull_batch;
#[cfg(all(
    feature = "net_pull_batch",
    feature = "motor",
    feature = "players",
    feature = "events"
))]
mod net_pull_exact;
#[cfg(all(
    feature = "net_pull_batch",
    feature = "motor",
    feature = "players",
    feature = "events"
))]
mod net_pull_roster;
#[cfg(all(
    feature = "net_pull_batch",
    feature = "motor",
    feature = "players",
    feature = "events"
))]
mod net_pull_states;
#[cfg(feature = "net_pull_batch")]
mod net_pull_views;
#[cfg(feature = "net_core")]
mod net_rest;
mod party_clock;
mod radio;
mod score_screen;
mod winner_reveal;

mod aw_effects;
mod net_say;
#[cfg(feature = "net_pack")]
mod net_sync;
#[cfg(feature = "net_core")]
mod net_tables;
#[cfg(all(feature = "motor", feature = "net_core"))]
mod net_unsent;
#[cfg(feature = "npc_ai_sched")]
mod npc_ai_ring;
#[cfg(feature = "npc_ai_senses")]
mod npc_ai_senses;
#[cfg(feature = "npc_ai_tree")]
mod npc_ai_tree;
#[cfg(feature = "npc_ai_world")]
mod npc_ai_world;
#[cfg(feature = "npc_director")]
mod npc_director;
#[cfg(feature = "npc_limbs")]
mod npc_limbs;
mod npc_lod_dials;
#[cfg(feature = "npc_steer")]
mod npc_steer;
#[cfg(feature = "npc_steer")]
mod npc_turns;
#[cfg(feature = "objective")]
mod objective;
#[cfg(all(
    feature = "net_pull_batch",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "net_pack",
    feature = "net_core",
    feature = "weapon_net"
))]
mod own_pull;
#[cfg(all(feature = "motor", feature = "players"))]
mod own_tick;
#[cfg(feature = "motor")]
mod parachute;
#[cfg(feature = "present")]
mod player_beams;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present"
))]
mod player_controller;
#[cfg(feature = "playlot")]
mod playlot;
#[cfg(feature = "playlot")]
mod playlot_port;
#[cfg(all(feature = "prey", feature = "npc_ai_think"))]
mod prey;
#[cfg(feature = "prop_field")]
mod prop_field;
#[cfg(all(feature = "seek", feature = "brain"))]
mod prophunt;
#[cfg(feature = "radar")]
mod radar;
#[cfg(feature = "audio")]
mod room_rays;
mod rope_view;
mod rounds;
#[cfg(feature = "runs")]
mod run_rows;
#[cfg(feature = "runs")]
mod runs;
mod save_keys;
mod server_frame;
mod session_list;
mod shell_flight;
#[cfg(feature = "present")]
mod shot_crowd;
#[cfg(feature = "present")]
mod shot_effects;
mod shot_frame;
#[cfg(feature = "audio")]
mod shot_impacts;
mod shot_play;
#[cfg(feature = "audio")]
mod shot_player;
mod shot_report;
#[cfg(feature = "weather")]
mod sky_light;
#[cfg(all(feature = "brain", feature = "decks"))]
mod smash;
#[cfg(feature = "weather")]
mod snow_live;
mod stall_watch;
#[cfg(feature = "present")]
mod stat_graph;
mod static_call;
mod stock;
#[cfg(feature = "crowd")]
mod stomp_pairs;
mod strike_bolts;
mod tag_declutter;
#[cfg(feature = "present")]
mod tag_judge;
mod threaded_load;
mod tick_stamps;
mod wall_run_pose;
#[cfg(feature = "weather")]
mod weather;
#[cfg(feature = "weather")]
mod weather_live;
#[cfg(feature = "weather")]
mod weather_roof;
#[cfg(all(feature = "course", feature = "hazards"))]
mod wipeout;
mod zone_weather;
// The same rules over the script's own objective objects.
#[cfg(feature = "world_hold")]
mod aw_reach;
#[cfg(feature = "world_hold")]
mod aw_rig;
#[cfg(all(feature = "motor", feature = "coast"))]
mod bot_guns;
mod bounded_buffer;
#[cfg(feature = "course")]
mod course;
mod course_nodes;
#[cfg(all(
    feature = "zones",
    feature = "weapon",
    feature = "motor",
    feature = "arms"
))]
mod course_tick;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "volumes",
    feature = "zones",
    feature = "arms"
))]
mod course_walk;
#[cfg(feature = "covering")]
mod covering;
#[cfg(all(feature = "motor", feature = "movers"))]
mod fc_map_moves;
#[cfg(all(feature = "movers", feature = "motor"))]
mod fc_map_use;
#[cfg(feature = "present")]
mod frame_tree;
#[cfg(feature = "movers")]
mod map_actions;
#[cfg(feature = "volumes")]
mod map_bombs;
#[cfg(feature = "movers")]
mod map_charges;
mod map_clock;
#[cfg(feature = "movers")]
mod map_entities;
#[cfg(all(feature = "volumes", feature = "movers"))]
mod map_geometry;
#[cfg(feature = "movers")]
mod map_glass;
#[cfg(feature = "movers")]
mod map_io;
#[cfg(feature = "movers")]
mod map_logic;
#[cfg(feature = "movers")]
mod map_movers;
#[cfg(feature = "movers")]
mod map_orders;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
#[cfg(feature = "motor")]
mod map_places;
#[cfg(feature = "movers")]
mod map_press;
mod map_prop_batch;
mod map_pulses;
#[cfg(feature = "movers")]
mod map_queue;
#[cfg(feature = "movers")]
mod map_runtime;
#[cfg(feature = "movers")]
mod map_shots;
#[cfg(all(feature = "volumes", feature = "movers"))]
mod map_sound;
#[cfg(feature = "movers")]
mod map_timers;
#[cfg(all(feature = "volumes", feature = "movers"))]
mod map_touch;
#[cfg(feature = "movers")]
mod map_triggers;
#[cfg(feature = "movers")]
mod map_use;
#[cfg(all(feature = "volumes", feature = "movers"))]
mod map_volumes;
#[cfg(feature = "motor")]
mod map_warp;
#[cfg(feature = "rank")]
mod match_tick;
mod mode_switch;
#[cfg(feature = "present")]
mod motor_fit;
#[cfg(feature = "movers")]
mod movers;
mod moves;
#[cfg(all(feature = "present", feature = "remote_render"))]
mod name_tags;
mod node_ref;
#[cfg(feature = "objective")]
mod objective_live;
#[cfg(feature = "world_hold")]
mod pack_pose;
#[cfg(feature = "panes")]
mod panes;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "timer"
))]
mod pickup_field;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod player_feed;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod player_hands;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "volumes"
))]
mod player_leave;
#[cfg(any(
    feature = "playlot",
    feature = "airdrift",
    feature = "buses",
    feature = "deathrun",
    feature = "witches",
    feature = "survivors"
))]
mod player_present;
mod player_rows;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod player_settled;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod player_spend;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod player_spread;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod player_state;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod player_takers;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "volumes"
))]
mod player_told;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "volumes"
))]
mod player_views;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod player_vitals;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "volumes"
))]
mod player_walk;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod player_zones;
#[cfg(feature = "players")]
mod list_rules;
mod players;
#[cfg(any(feature = "brain", feature = "clips"))]
mod pool;
mod port_arena_weapons;
mod port_game_zombie_zone;
mod port_groupc;
#[cfg(feature = "audio")]
mod port_gs_audio;
mod port_gs_camera;
mod port_gs_game;
mod port_gs_logic;
#[cfg(feature = "movers")]
mod port_gs_map;
#[cfg(all(feature = "navbuild", feature = "senses", feature = "npc_ai_think"))]
mod port_gs_npc;
mod port_gs_physics;
mod port_gs_player_char;
mod port_gs_profiler;
mod port_gs_props;
mod port_gs_server_deploy;
#[cfg(feature = "spawn")]
mod port_gs_spawn;
mod port_gs_team;
mod port_gs_user_avatar;
mod port_gs_weapon;
#[cfg(feature = "pose")]
mod pose;
#[cfg(feature = "world_hold")]
mod pose_frame;
#[cfg(all(feature = "arms", feature = "world_hold"))]
mod posed_box;
#[cfg(feature = "predict")]
mod predict;
#[cfg(feature = "present")]
mod present;
#[cfg(feature = "procgen")]
mod procgen;
#[cfg(feature = "present")]
mod profiler_frames;
#[cfg(feature = "present")]
mod profiler_watch;
#[cfg(feature = "seek")]
mod prop_boxes;
mod puddle;
#[cfg(feature = "pvs")]
mod pvs;
#[cfg(feature = "ragdoll")]
mod ragdoll;
mod random;
#[cfg(feature = "rank")]
mod rank;
#[cfg(feature = "world_hold")]
mod reload_seq;
#[cfg(feature = "remote_render")]
mod remote_close;
#[cfg(feature = "remote_render")]
mod remote_render;
#[cfg(feature = "remote_render")]
mod remote_rows;
mod replay;
#[cfg(feature = "world_hold")]
mod reticle_view;
#[cfg(feature = "present")]
mod ribbons;
#[cfg(feature = "road")]
mod road;
#[cfg(all(feature = "road", feature = "vehicle"))]
mod road_conditions;
#[cfg(all(feature = "motor", feature = "coast"))]
mod roster_bots;
#[cfg(all(feature = "motor", feature = "volumes"))]
mod roster_fill;
#[cfg(feature = "motor")]
mod roster_guns;
#[cfg(feature = "motor")]
mod roster_hooks;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod roster_lane;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view"
))]
mod roster_lanes;
#[cfg(feature = "motor")]
mod roster_leave;
#[cfg(feature = "motor")]
mod roster_reads;
#[cfg(all(feature = "motor", feature = "coast"))]
mod roster_setup;
#[cfg(feature = "motor")]
mod roster_step;
#[cfg(feature = "motor")]
mod roster_tick;
#[cfg(feature = "motor")]
mod roster_tick_effects;
#[cfg(feature = "motor")]
mod roster_tick_end;
#[cfg(feature = "motor")]
mod roster_turn;
#[cfg(feature = "motor")]
mod roster_walk;
#[cfg(feature = "route")]
mod route;
mod runtime_nodes;
mod scheduler;
#[cfg(feature = "world_hold")]
mod scope_glass;
#[cfg(feature = "rank")]
mod score_table;
mod script_answers;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod script_player;
#[cfg(all(feature = "motor", feature = "net_pack", feature = "weapon_net"))]
mod seat;
#[cfg(feature = "figure")]
mod secondary;
mod seek;
mod seeker;
#[cfg(feature = "senses")]
mod senses;
#[cfg(all(feature = "motor", feature = "players", feature = "events"))]
mod server_tick;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon"
))]
mod server_walk;
mod service_frames;
mod settings;
#[cfg(feature = "world")]
mod sever;
#[cfg(feature = "present")]
mod shells;
#[cfg(feature = "net_bits")]
mod shot_aim;
#[cfg(feature = "weapon")]
mod shot_tally;
#[cfg(feature = "weapon")]
mod shot_trace;
#[cfg(feature = "weapon")]
mod shots;
#[cfg(feature = "motor")]
mod sides;
#[cfg(feature = "brain")]
mod sight;
#[cfg(feature = "present")]
mod sight_mesh;
#[cfg(feature = "figure")]
mod skin_mesh;
#[cfg(feature = "snapshot")]
mod snapshot;
#[cfg(feature = "snapshot_batch")]
mod snapshot_batch;
#[cfg(feature = "net_bits")]
mod snapshot_hold;
#[cfg(feature = "spawn")]
mod spawn;
mod spawn_clock;
#[cfg(feature = "spawn")]
mod spawn_sight;
#[cfg(feature = "spawn")]
mod spawn_watch;
#[cfg(all(feature = "motor", feature = "players"))]
mod spectate;
mod spectate_camera;
mod spectate_history;
#[cfg(feature = "seek")]
mod stand_ins;
#[cfg(feature = "rank")]
mod stat_feed;
#[cfg(feature = "rank")]
mod stat_tally;
#[cfg(feature = "snapshot_batch")]
mod state_mirror;
#[cfg(any(feature = "trace", feature = "prop_field"))]
mod stir;
#[cfg(feature = "figure")]
mod support_hand;
#[cfg(all(feature = "motor", feature = "surf_cache"))]
mod surf_ahead;
mod surf_book;
#[cfg(feature = "surf_cache")]
mod surf_cache;
#[cfg(all(feature = "motor", feature = "surf_cache"))]
mod surf_pilot;
#[cfg(any(feature = "surf_cache", feature = "present"))]
mod surf_ride;
#[cfg(all(feature = "motor", feature = "surf_cache"))]
mod surf_sim;
#[cfg(feature = "survivors")]
mod survivors;
#[cfg(feature = "audio")]
mod synth;
#[cfg(feature = "brain")]
mod think_all;
#[cfg(feature = "brain")]
mod think_mt;
#[cfg(feature = "threat")]
mod threat;
#[cfg(feature = "present")]
mod thrown;
#[cfg(feature = "bots")]
mod tier;
#[cfg(feature = "timer")]
mod timer;
mod timer_port;
#[cfg(feature = "present")]
mod toy_box;
mod toy_knocks;
#[cfg(all(feature = "grid2d", feature = "present"))]
mod toy_push;
mod toy_swings;
#[cfg(feature = "trace")]
mod trace_mirror;
#[cfg(feature = "traps")]
mod traps;
mod traverse;
mod tree_root;
mod tree_watch;
#[cfg(feature = "unlag")]
mod unlag;
#[cfg(all(
    feature = "present",
    feature = "motor",
    feature = "players",
    feature = "unlag"
))]
mod unlag_shown;
#[cfg(feature = "vehicle")]
mod vehicle;
#[cfg(feature = "vehicle")]
mod vehicle_anim;
#[cfg(feature = "vehicle")]
mod vehicle_client;
#[cfg(any(feature = "vehicle", feature = "motor"))]
mod vehicle_eye;
#[cfg(feature = "vehicle")]
mod vehicle_fleet;
#[cfg(feature = "vehicle")]
mod vehicle_game;
#[cfg(feature = "vehicle")]
mod vehicle_haul;
#[cfg(feature = "vehicle")]
mod vehicle_match;
#[cfg(feature = "vehicle")]
mod vehicle_mind;
#[cfg(feature = "vehicle")]
mod vehicle_mounts;
#[cfg(feature = "vehicle")]
mod vehicle_net;
#[cfg(feature = "vehicle")]
mod vehicle_people;
#[cfg(feature = "vehicle")]
mod vehicle_port;
#[cfg(feature = "vehicle")]
mod vehicle_ride;
#[cfg(feature = "vehicle")] // for vehicle_game's by-name reads
mod view_follow;
#[cfg(all(feature = "world_hold", feature = "net_history"))]
mod view_frame;
mod view_hand;
#[cfg(feature = "world_hold")]
mod view_hands;
#[cfg(feature = "weapon")]
mod view_lights;
#[cfg(feature = "vehicle")] // view_follow's magazine hand
mod view_magazine;
#[cfg(feature = "world_hold")]
mod view_reload;
#[cfg(feature = "interp")]
mod view_targets;
#[cfg(feature = "audio")]
mod voice;
mod voice_port;
#[cfg(feature = "volumes")]
mod volumes;
mod vote_tick;
mod walk_hooks;
#[cfg(feature = "weapon")]
mod weapon;
#[cfg(feature = "world_hold")]
mod weapon_cycle;
mod weapon_fire;
#[cfg(feature = "weapon")]
mod weapon_lanes;
#[cfg(feature = "weapon_net")]
mod weapon_net;
#[cfg(feature = "world_hold")]
mod weapon_pose;
#[cfg(feature = "weapon")]
mod weapon_reach;
#[cfg(all(
    feature = "zones",
    feature = "weapon",
    feature = "motor",
    feature = "arms"
))]
mod weapon_rest;
mod weapon_ticks;
#[cfg(feature = "witches")]
mod witches;
#[cfg(any(feature = "net_core", feature = "npc_ai_think"))]
mod workers;
#[cfg(feature = "world")]
mod world;
#[cfg(feature = "world_hold")]
mod world_reload;

#[cfg(feature = "world_hold")]
mod aw_world_ticks;
#[cfg(all(feature = "prey", feature = "npc_ai_think"))]
mod pack_clock;
#[cfg(any(feature = "creature", feature = "survivors"))]
mod pack_factor;
#[cfg(feature = "survivors")]
mod round_clock;
#[cfg(feature = "survivors")]
mod round_module;
mod round_use;
#[cfg(feature = "world_hold")]
mod weapon_fx;
mod who_lives;
#[cfg(feature = "world")]
mod world_access;
#[cfg(feature = "world_hold")]
mod world_awake;
#[cfg(feature = "world")]
mod world_back;
#[cfg(all(feature = "world", feature = "objective"))]
mod world_flags;
#[cfg(feature = "world")]
mod world_flat;
#[cfg(feature = "world")]
mod world_guests;
#[cfg(all(feature = "world", feature = "arms", feature = "world_hold"))]
mod world_gun_walls;
#[cfg(feature = "world")]
mod world_hands;
#[cfg(feature = "world_hold")]
mod world_hold;
#[cfg(feature = "world")]
mod world_lamps;
#[cfg(feature = "world")]
mod world_net;
#[cfg(all(feature = "world", feature = "objective"))]
mod world_objectives;
#[cfg(feature = "world")]
mod world_read;
#[cfg(feature = "world_hold")]
mod world_settled;
#[cfg(feature = "world")]
mod world_shots;
#[cfg(feature = "world")]
mod world_systems;
#[cfg(feature = "world_hold")]
mod world_wall_probe;
#[cfg(feature = "world")]
mod world_walls;
#[cfg(feature = "figure")]
mod worn_pose;
#[cfg(feature = "present")]
mod worn_trail;
#[cfg(feature = "world_hold")]
mod zee_weapons;
#[cfg(all(feature = "npc_ai_think", feature = "creature"))]
mod zhm;
#[cfg(feature = "zombie")]
mod zombie;
#[cfg(feature = "zombie")]
mod zombie_body;
#[cfg(all(feature = "zombie", feature = "figure"))]
mod zombie_legs;
#[cfg(feature = "zones")]
mod zones;
#[cfg(all(feature = "zombie", feature = "figure", feature = "present"))]
mod zz;
mod zz_after;
#[cfg(all(
    feature = "npc_ai_world",
    feature = "survivors",
    feature = "weapon",
    feature = "zombie"
))]
mod zz_arms;
#[cfg(feature = "zombie")]
mod zz_asks;
#[cfg(feature = "zombie")]
mod zz_ballistics;
#[cfg(feature = "survivors")]
mod zz_bodies;
#[cfg(feature = "zombie")]
mod zz_bullet_wire;
#[cfg(feature = "survivors")]
mod zz_carry_watch;
mod zz_client_fx;
mod zz_client_tick;
#[cfg(feature = "zombie")]
mod zz_disasters;
#[cfg(all(
    feature = "killview",
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "weapon",
    feature = "present",
    feature = "survivors",
    feature = "zombie"
))]
mod zz_frame;
#[cfg(feature = "survivors")]
mod zz_gait;
#[cfg(feature = "zombie")]
mod zz_hands;
mod zz_holds;
mod zz_horde_tick;
#[cfg(all(feature = "survivors", feature = "brain"))]
mod zz_killcam_play;
mod zz_line;
#[cfg(feature = "world_hold")]
mod zz_medieval;
#[cfg(all(feature = "survivors", feature = "interp"))]
mod zz_mirrors;
#[cfg(feature = "world_hold")]
mod zz_modern;
#[cfg(feature = "survivors")]
mod zz_modifiers;
#[cfg(feature = "survivors")]
mod zz_motor_turns;
mod zz_music;
#[cfg(feature = "survivors")]
mod zz_narrow;
#[cfg(all(feature = "survivors", feature = "senses"))]
mod zz_nav_label;
#[cfg(feature = "survivors")]
mod zz_npc_threads;
#[cfg(all(feature = "survivors", feature = "present"))]
mod zz_onlookers;
mod zz_own;
#[cfg(feature = "survivors")]
mod zz_pins;
mod zz_present;
#[cfg(feature = "survivors")]
mod zz_prompt;
#[cfg(feature = "survivors")]
mod zz_prop_carry;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view",
    feature = "survivors",
    feature = "zombie",
    feature = "weapon"
))]
mod zz_roster;
#[cfg(feature = "survivors")]
mod zz_rules;
mod zz_rules_box;
mod zz_rules_horde;
mod zz_rules_waves;
#[cfg(feature = "zombie")]
mod zz_shot_hits;
#[cfg(all(feature = "survivors", feature = "threat", feature = "seek"))]
mod zz_sight;
#[cfg(all(
    feature = "motor",
    feature = "players",
    feature = "events",
    feature = "hull_view",
    feature = "survivors",
    feature = "zombie",
    feature = "weapon",
    feature = "timer"
))]
mod zz_small_ticks;
#[cfg(all(feature = "zombie", feature = "survivors", feature = "motor"))]
mod zz_stuck;
mod zz_surfaces;
#[cfg(feature = "survivors")]
mod zz_survivor;
#[cfg(all(feature = "survivors", feature = "brain", feature = "interp"))]
mod zz_team;
mod zz_tick;
mod zz_ticks;
#[cfg(feature = "survivors")]
mod zz_turn;
#[cfg(feature = "survivors")]
mod zz_walkers;
#[cfg(feature = "zombie")]
mod zz_world_wire;

struct GSSimExtension;

#[gdextension]
unsafe impl ExtensionLibrary for GSSimExtension {}
