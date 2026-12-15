// Chunk updates and render loading feed the visible world. Only LOD builders
// participate in dynamic background placement.
{"DH-Chunk Update", MOD_EXACT, BAMBOO_THREAD_NORMAL},
{"DH-Render Loade", MOD_EXACT, BAMBOO_THREAD_NORMAL},
{"DH-LOD Builder", MOD_PREFIX, BAMBOO_THREAD_BUILDER},
