/* SPDX-License-Identifier: GPL-3.0-or-later */
/* S4 task 3a: sizes and offsets of the engine's in-memory brush-model structs (com_model.h,
 * xash3d_mathlib.h, bspfile.h), compiled with the same defines, includes and target flags as
 * engine/common/mod_bmodel.c in the SSE2 reference build. Prints "name value" lines. */
#include <stdio.h>
#include <stddef.h>
#include "common.h"
#include "mod_local.h"
#include "server.h"

#define S(t) printf("sizeof(%s) %zu\n", #t, sizeof(t))
#define O(t, f) printf("offsetof(%s,%s) %zu\n", #t, #f, offsetof(t, f))

int main(void)
{
	S(model_t); O(model_t, name); O(model_t, type); O(model_t, flags); O(model_t, mins); O(model_t, maxs);
	O(model_t, radius); O(model_t, firstmodelsurface); O(model_t, nummodelsurfaces); O(model_t, numsubmodels);
	O(model_t, submodels); O(model_t, numplanes); O(model_t, planes); O(model_t, numleafs); O(model_t, leafs);
	O(model_t, numvertexes); O(model_t, vertexes); O(model_t, numedges); O(model_t, edges16); O(model_t, numnodes);
	O(model_t, nodes); O(model_t, numtexinfo); O(model_t, texinfo); O(model_t, numsurfaces); O(model_t, surfaces);
	O(model_t, numsurfedges); O(model_t, surfedges); O(model_t, numclipnodes); O(model_t, clipnodes16);
	O(model_t, nummarksurfaces); O(model_t, marksurfaces); O(model_t, hulls); O(model_t, numtextures);
	O(model_t, textures); O(model_t, visdata); O(model_t, lightdata); O(model_t, entities);
	S(hull_t); O(hull_t, clipnodes16); O(hull_t, planes); O(hull_t, firstclipnode); O(hull_t, lastclipnode);
	O(hull_t, clip_mins); O(hull_t, clip_maxs);
	S(mplane_t); O(mplane_t, normal); O(mplane_t, dist); O(mplane_t, type); O(mplane_t, signbits);
	S(mnode_t); O(mnode_t, contents); O(mnode_t, minmaxs); O(mnode_t, parent); O(mnode_t, plane);
	O(mnode_t, children_); O(mnode_t, firstsurface_0); O(mnode_t, numsurfaces_0);
	S(mleaf_t); O(mleaf_t, contents); O(mleaf_t, minmaxs); O(mleaf_t, parent); O(mleaf_t, compressed_vis);
	O(mleaf_t, firstmarksurface); O(mleaf_t, nummarksurfaces); O(mleaf_t, cluster); O(mleaf_t, ambient_sound_level);
	S(msurface_t); O(msurface_t, plane); O(msurface_t, flags); O(msurface_t, firstedge); O(msurface_t, numedges);
	O(msurface_t, texturemins); O(msurface_t, extents); O(msurface_t, texinfo); O(msurface_t, styles); O(msurface_t, info);
	S(mextrasurf_t); O(mextrasurf_t, mins); O(mextrasurf_t, maxs); O(mextrasurf_t, origin); O(mextrasurf_t, surf);
	O(mextrasurf_t, bevel);
	S(mfacebevel_t); O(mfacebevel_t, edges); O(mfacebevel_t, numedges); O(mfacebevel_t, origin);
	O(mfacebevel_t, radius); O(mfacebevel_t, contents);
	S(mtexinfo_t); O(mtexinfo_t, vecs); O(mtexinfo_t, faceinfo); O(mtexinfo_t, texture); O(mtexinfo_t, flags);
	S(texture_t); O(texture_t, name); O(texture_t, width); O(texture_t, height); O(texture_t, anim_total);
	O(texture_t, anim_min); O(texture_t, anim_max); O(texture_t, anim_next); O(texture_t, alternate_anims);
	S(dmodel_t); O(dmodel_t, mins); O(dmodel_t, maxs); O(dmodel_t, origin); O(dmodel_t, headnode);
	O(dmodel_t, visleafs); O(dmodel_t, firstface); O(dmodel_t, numfaces);
	S(mclipnode16_t); O(mclipnode16_t, planenum); O(mclipnode16_t, children);
	S(medge16_t); S(mvertex_t);
	O(msurface_t, samples); O(model_t, numframes);
	S(areanode_t); O(areanode_t, axis); O(areanode_t, dist); O(areanode_t, children);
	S(server_physics_api_t); O(server_physics_api_t, pfnGetModel); O(server_physics_api_t, pfnGetHeadnode);
	printf("value(mod_brush) %d\n", (int)mod_brush);
	printf("value(AREA_NODES) %d\n", AREA_NODES);
	printf("value(MAX_MODELS) %d\n", MAX_MODELS);
	return 0;
}
