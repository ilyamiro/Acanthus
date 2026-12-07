//! Video playback widget exposing [`acanthus_scene::VideoPlayer`] under the component contract.

use acanthus_scene::{FfmpegDecoder, FillMode, Node, NodeId, Scene, VideoPlayer};

use crate::component::{Component, Prop, PropSpec, Props};

/// Component contract wrapper named `Video` for declarative `.acn` video playback and wallpapers.
pub struct VideoComponent;

impl Component for VideoComponent {
    fn name(&self) -> &'static str {
        "Video"
    }

    fn props(&self) -> &'static [PropSpec] {
        const PROPS: &[PropSpec] = &[
            PropSpec::text("source", || Prop::text("")),
            PropSpec::number("width", || Prop::number(320.0)),
            PropSpec::number("height", || Prop::number(180.0)),
            PropSpec::bool("playing", || Prop::bool(true)),
            PropSpec::bool("looping", || Prop::bool(true)),
            PropSpec::bool("muted", || Prop::bool(true)),
            PropSpec::text("fill_mode", || Prop::text("crop")),
        ];
        PROPS
    }

    fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
        let source = props.text("source");
        let width = props.number("width");
        let height = props.number("height");
        let playing = props.bool("playing");
        let looping = props.bool("looping");
        let muted = props.bool("muted");
        let fill = parse_fill_mode(&props.text("fill_mode").get_untracked());
        let path = source.get_untracked();
        if !path.is_empty()
            && let Ok(decoder) = FfmpegDecoder::open(&path)
        {
            let player = VideoPlayer::start_worker(
                Box::new(decoder),
                playing.get_untracked(),
                looping.get_untracked(),
                muted.get_untracked(),
            );
            let node = scene.video_owned(parent, player, fill);
            if let Some(n) = scene.get_mut(node) {
                n.width = Some(width);
                n.height = Some(height);
            }
            return node;
        }
        let _ = (playing, looping, muted);
        scene.add(parent, Node::image(source).width(width).height(height).fill_mode(fill))
    }
}

/// Convenience prop helper validating a `Video` fill mode name.
pub fn parse_fill_mode(name: &str) -> FillMode {
    match name {
        "stretch" => FillMode::Stretch,
        "fit" => FillMode::PreserveAspectFit,
        "pad" => FillMode::Pad,
        _ => FillMode::PreserveAspectCrop,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acanthus_scene::Fonts;

    #[test]
    fn video_component_builds_through_registry() {
        let registry = crate::standard_registry();
        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        let node = registry
            .build(
                "Video",
                &mut scene,
                root,
                vec![
                    ("width".into(), Prop::number(640.0)),
                    ("height".into(), Prop::number(360.0)),
                    ("looping".into(), Prop::bool(true)),
                    ("muted".into(), Prop::bool(true)),
                ],
            )
            .unwrap();
        scene.frame();
        assert!(scene.get(node).is_some());
    }
}
