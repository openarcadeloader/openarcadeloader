# Character reconstruction checkpoint — 26 December 2026

Jack and Betty remain the priority. The normal TSV configuration uses the earlier
v2 direction selected by the user, with Jack's continuous torso-to-head neck,
reduced neck radius and lower collar. Later NPC/native heads were rejected for
these two characters and remain optional, disabled in their current rows.
Bruce and Doctor changes are preliminary; neither likeness is accepted.

## FaceFit Jack prototype

The user reviewed the new Jack prototype and found it much better. It is still
unfinished: eyelids, nose, jaw planes and the hair silhouette need refinement.
The default game build continues to use v2. The FaceFit test is a separate copy.

All models, extracted video frames, Blender/Python dependencies and experiments
remain in the ignored local kit, relative to the repository root:

- `games/arcadepc/MonsterEye5D-characters-kit/work/facefit-mpfb/`
- `out/jack-04/jack-facefit-review.blend`: editable prototype with packed textures.
- `out/jack-04/comparison.jpg`: reference, textured render and same geometry in clay.
- `out/jack-04/game/`: baked atlas and exported head/eye/hair geometry.
- `work/review-facefit-game/` (relative to the kit): isolated game for user testing.
- `REPORT.md` (kit root): detailed experiment history and validation limitations.

The FaceFit paths beginning `out/` above are relative to `work/facefit-mpfb/`.
The source is the user's `kqHxvqKdeJQ` video at approximately 633.6 seconds for
the neutral texture, plus the earlier multi-view shape fit. No generated image
restoration was used. The first unbounded fit and initial generic fringe were
rejected. Lower landmark error is not proof of likeness.

## Isolated game importer

`MonsterEyeFaceFitTest.cs` imports the saved export, preserves the original face's
63 bones and hair's one bone, checks bind poses and normalized weights, and
replaces only Jack's objects 64, 105, 146 and 156 in `sharedassets2.assets`.
It refuses destinations whose final directory is not `review-facefit-game`.
It does not rebuild stages or alter the original game. Prepare the separate
copy from current level data, then transfer the accepted character baseline
before applying this importer; the original game's face objects are missing.

To compile the standalone importer from the repository root:

```sh
mcs -nologo -r:System.Drawing.dll -main:FaceFitTestMain \
  -out:/tmp/MonsterEyeFaceFitTest.exe tools/monster-eye/*.cs
mono /tmp/MonsterEyeFaceFitTest.exe \
  games/arcadepc/MonsterEye5D-characters-kit/work/review-facefit-game \
  tools/monster-eye \
  games/arcadepc/MonsterEye5D-characters-kit/work/facefit-mpfb/out/jack-04/game
```

The Blender export script remains at `work/facefit-mpfb/export-jack-game.py`
in the kit. It removes MPFB's extra neck, closes the underside, bakes the face
and eyes to the existing face cell, and exports geometry in interocular units.
The rest of the body's texture atlas is preserved. Default rebuilds do not
invoke the importer; `build.sh` explicitly selects the normal entry point.

## Checks and remaining review

The isolated FaceFit face has 19,390 vertices, the hair 8,486. Both are below
Unity 4.6's vertex limit. Bone order/count, bind matrices, finite coordinates,
indices and weight sums passed checks. Two original intro pose samples rendered
with the existing body/neck; the mouth changes between samples. These are static
animation samples, not a complete runtime speaking/blinking test.

Serialized comparison with the accepted character copy found only objects
64, 105, 146 and 156 different. Comparison with the current original game found
changes confined to the allowed Jack/Betty objects; unrelated objects match.

The visible game launch has **not been confirmed**. The first attempt lacked the
private payload folder; that was copied from the working review setup. The next
attempt used stale X11 authentication. The current Xwayland path was discovered
and a retry started. The log subsequently recorded a payload connection and an
exit-key shutdown (exit status 0). Launch/process cleanup was interrupted by
the user's request to commit progress. This is not a completed visual review.
Check the FaceFit launch/prefix processes before retrying; never stop someone
else's game. Live neck attachment, blinking, speaking, hair culling and intro
continuity still require review. The accepted v2 copy remains available.

## Refinement 05 (local, after the checkpoint commit)

The next local prototype is `work/facefit-mpfb/out/jack-05/` under the kit.
It preserves the preferred jack-04 head direction with modest nose/lid/brow
adjustments, a fuller swept fringe, shorter separate nape locks and reference
hair detail projected onto the front. `comparison-before-after.jpg` and
`comparison.jpg` expose texture and geometry separately; the README records
exact changes and remaining crown/side texture limitations.

A fresh current-data test copy is `work/facefit-v5/review-facefit-game/`, with
launcher `work/facefit-v5/run-review.sh`. The previous FaceFit copy is retained.
The face has 19,384 vertices/63 bones; hair 37,332/1. Original bind poses and
weight/index checks passed; four original intro poses were rendered. Live
speaking/blinking review of this version remains pending. Generated assets
and Blender Python remain local in the ignored kit.

## Betty FaceFit 01 (local, after the checkpoint commit)

`work/facefit-mpfb/out/betty-01/` in the kit now contains a fitted female MPFB
head with separate green eyes, centre-parted hair/ponytail and closed sunglasses.
The main reference is the user's 1440p me2 frame 268.5, with 268/269/270 views.
`comparison.jpg`, `comparison-before-after.jpg`, `comparison-multiview.jpg`,
`game-poses-before-after.jpg` and the packed `betty-facefit-review.blend` are ready.
The local README records fitting, source crops, script paths and limitations.

The isolated importer now takes optional fourth argument `Jack|Betty` (default
Jack). Jack 05 reimport was byte-identical to the prior review. Betty replaces
only 69,101,153,160, using her atlas cell and all original 63 face / 12 hair bones.
Final face vertices: 23,314; hair: 36,170. Bind matrices, finite normalized skin
weights, indices and Unity vertex limits passed. A texture overlap found during
review was fixed with disjoint head/eye/glasses bake regions; lenses were closed
for culling. Four original intro pose samples were rerendered after these fixes.

The new game is `work/facefit-betty/review-facefit-game/`, launcher
`work/facefit-betty/run-review.sh`, private prefix `monstereye-facefit-betty`,
port 33723. It contains Jack 05 plus Betty 01, using fresh current original stage
data. Serialized changes are confined to allowed character objects. Normal v2
configuration and earlier review copies remain unchanged. Live playback was not
run; speaking/blinking and hair transitions remain unaccepted. Profile hair,
sunglasses placement and rear ponytail fitting still need refinement. Uncommitted.

### Betty 02 — sunglasses seating

The user found Betty 01 better but flagged floating sunglasses. Local
`work/facefit-mpfb/out/betty-02/` now contains a curved frame seated against the
hair/head, with fitted hinges and arms. `sunglasses-before-after.jpg` compares
identical front/35-degree/profile cameras; `game-sunglasses-poses.jpg` checks four
original intro samples. Packed `betty-facefit-review.blend` retained separately.
The existing `work/facefit-betty/run-review.sh` now launches Betty02 plus Jack05.
Only serialized101/160 differ from Betty01; head/eyes/hair geometry and hair
texture remain identical. Face28,659 vertices/63bones; hair36,170/12. Bind poses,
finite normalized weights and vertex limits pass. Live playback still not reviewed.

### Betty 03 — profile hair checkpoint

Local `work/facefit-mpfb/out/betty-03/` replaces the short stacked profile locks
with longer continuous curtains fitted against the front and profile references.
The scalp cap flows toward the existing rear tie; the ponytail is retained.
The hair texture combines the existing local reference crops with a procedural
cap. The accepted Betty02 head, eyes and seated sunglasses are unchanged.
`profile-before-after.jpg` and `hair-before-after.jpg` compare matching cameras.

The importer blends curtain roots smoothly from the head into the original side
hair chains. Both C# entry points compile. The isolated test import passes the
original 63 face / 12 hair bind poses, finite normalized weights and vertex limit
checks (28,659 face vertices; 36,498 hair vertices). Compared with Betty02, only
serialized hair objects 69 and 153 differ; Jack and unrelated objects match.
Four static original intro poses were checked. Small scalp intersections found
in those poses prompted an additional 4mm cap clearance adjustment, saved in the
packed Blender scene and reference renders. At this checkpoint that final cap
adjustment still needs re-export, re-import and pose verification. The local
test game contains the preceding Betty03 import. Live playback remains pending.

Generated models, reference textures, fitting/export scripts and test games stay
in the ignored character kit; this Git checkpoint contains importer code and
progress notes, not those generated assets.
