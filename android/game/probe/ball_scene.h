#ifndef BAMBOO_BALL_SCENE_H
#define BAMBOO_BALL_SCENE_H

#include <stdbool.h>

typedef struct BambooBallScene BambooBallScene;

typedef struct { unsigned triangles, draws; } BambooBallSceneGeometry;

BambooBallScene *bamboo_ball_scene_create(int width, int height, bool heavy);
void bamboo_ball_scene_resize(BambooBallScene *scene, int width, int height);
void bamboo_ball_scene_prepare(BambooBallScene *scene, double elapsed_seconds, float jump_height);
BambooBallSceneGeometry bamboo_ball_scene_draw(const BambooBallScene *scene);
unsigned bamboo_ball_scene_error(const BambooBallScene *scene);
BambooBallSceneGeometry bamboo_ball_scene_geometry(const BambooBallScene *scene);

#endif
