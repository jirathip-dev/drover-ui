# Scene mode

Scene mode is a full-screen animated view of the fleet: every repo's lanes as sprites in the theme pack's world,
moving with their state. It suits a spare monitor or a phone propped on the desk.

- **Open and close:** the `scene` button in the header, or `s`. The choice is remembered, so a board left in
  Scene mode opens in it.
- **Move between repos:** `←` and `→`, a horizontal swipe or a sideways trackpad scroll.
- **Look closer:** tap a lane or an issue to open its sheet.
- **Day and night:** in the outdoor scenes, the header's light button cycles the sky between following the clock
  (`A`, auto), day and night. The choice is remembered.

The `farm` scene is drawn in code (`dist/scene.js`: sky, clouds, hills and grass that sway in one wind); `bush`,
`garden` and `kitchen` draw their sprites over the pack's `scene.svg`. `terminal` has no scene.
