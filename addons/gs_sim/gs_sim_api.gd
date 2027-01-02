extends RefCounted

## GameSpice Sim's API level; the bumping rule is on GameSpice Core's GSAddonApi.
## LEVEL rises by one for anything new a game could call; OLDEST rises to LEVEL when
## something a game could have called is removed or changes meaning.

# What each level added: docs/api-levels.md (a new level adds its line there).
const LEVEL := 1130
const OLDEST := 1129
