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
