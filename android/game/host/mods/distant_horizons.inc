// Chunk updates and render loading feed the visible world. Only LOD builders
// use the builder baseline. The closed loop also samples busy mod feeders.
{"DH-Chunk Update", MOD_EXACT, BAMBOO_THREAD_NORMAL},
{"DH-Render Loade", MOD_EXACT, BAMBOO_THREAD_NORMAL},
{"DH-LOD Builder", MOD_PREFIX, BAMBOO_THREAD_BUILDER},
