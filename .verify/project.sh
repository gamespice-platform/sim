#!/bin/bash
# Minimal project holding gs-sim as install.sh laid it out; prints GSSIM_CHECK once it runs.
set -euo pipefail
P="$1"; mkdir -p "$P/addons"; cp -R addons/gs_sim "$P/addons/"
cat > "$P/project.godot" <<'EOF'
config_version=5
[application]
config/name="gssimcheck"
run/main_scene="res://main.tscn"
config/features=PackedStringArray("4.7")
config/icon="res://icon.svg"
[rendering]
renderer/rendering_method="gl_compatibility"
renderer/rendering_method.mobile="gl_compatibility"
textures/vram_compression/import_etc2_astc=true
EOF
echo '<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128"><rect width="128" height="128"/></svg>' > "$P/icon.svg"
printf '[gd_scene load_steps=2 format=3]\n[ext_resource type="Script" path="res://main.gd" id="1"]\n[node name="Main" type="Node"]\nscript = ExtResource("1")\n' > "$P/main.tscn"
cat > "$P/main.gd" <<'EOF'
extends Node

func _ready() -> void:
	var found := []
	for c in ClassDB.get_class_list():
		if c.begins_with("GSSim"):
			found.append(c)
	var made: Object = ClassDB.instantiate(&"GSSimThinkPacer") if ClassDB.class_exists(&"GSSimThinkPacer") else null
	var line := "GSSIM_CHECK classes=%d instantiated=%s os=%s" % [found.size(), made != null, OS.get_name()]
	print(line)
	FileAccess.open("user://gssim.txt", FileAccess.WRITE).store_string(line + "\n")
EOF
cat > "$P/export_presets.cfg" <<'EOF'
[preset.0]
name="Android"
platform="Android"
export_filter="all_resources"
[preset.0.options]
gradle_build/use_gradle_build=false
architectures/arm64-v8a=false
architectures/x86_64=true
package/unique_name="net.gamespice.gssimcheck"
package/signed=true
[preset.1]
name="iOS"
platform="iOS"
export_filter="all_resources"
[preset.1.options]
architectures/arm64=true
application/app_store_team_id="ABCDE12345"
application/bundle_identifier="net.gamespice.gssimcheck"
application/export_project_only=true
EOF
