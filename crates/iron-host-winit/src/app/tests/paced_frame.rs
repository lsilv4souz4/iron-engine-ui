//! A frame asked for by automation (an MCP wait) comes on the display's
//! clock: one refresh after the last scene, not at once. Asked for with an
//! immediate redraw, a wait on a still screen spun the loop (each frame
//! skipped its paint, presented nothing, and nothing held the next one back):
//! about 2,000 frames a second at full CPU, and a script's frame budget
//! (`max_frames: 240`) lasted a tenth of a second.
use super::*;
use iron_engine_core::core::widget::FlexContainer;

#[test]
fn a_paced_frame_comes_one_refresh_after_the_last_scene() -> Result<(), String> {
    let mut app = WinitApp::new("Paced", 400, 300).with_root(FlexContainer::col());
    assert!(app.build_main_scene(400, 300));
    let built = crate::HostInstant::now();
    assert_eq!(
        app.paced_frame_deadline(built),
        None,
        "nothing asked: no deadline"
    );
    app.request_paced_frame();
    let interval = app.animation_interval();
    let due = app
        .paced_frame_deadline(built)
        .ok_or("a deadline, not a frame at once")?;
    assert!(due > built, "{due:?} is after the scene");
    assert!(
        due <= built + interval,
        "within one refresh ({interval:?}) of the scene"
    );
    assert!(app.paced_frame_pending(), "still owed before its time");
    // Its time came: the loop asks for the redraw and keeps no deadline.
    assert_eq!(app.paced_frame_deadline(built + interval), None);
    assert!(!app.paced_frame_pending(), "asked once");
    Ok(())
}

#[test]
fn a_scene_built_meanwhile_answers_the_paced_frame() {
    let mut app = WinitApp::new("Paced", 400, 300).with_root(FlexContainer::col());
    assert!(app.build_main_scene(400, 300));
    app.request_paced_frame();
    // Another redraw (an animation, input) built a scene first: that is the
    // frame the automation waited for.
    assert!(app.build_main_scene(400, 300));
    assert!(!app.paced_frame_pending());
    assert_eq!(app.paced_frame_deadline(crate::HostInstant::now()), None);
}
