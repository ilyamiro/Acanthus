//! Theme-driven widget library for Acanthus built on the reactive scene graph and component contract.
#![deny(missing_docs)]

pub mod button;
pub mod chart;
pub mod choice;
pub mod component;
pub mod dialog;
pub mod dropdown;
pub mod marquee;
pub mod menu;
pub mod popup_frame;
pub mod primitives;
pub mod profiler;
pub mod progress;
pub mod screencopy;
pub mod scrollbar;
pub mod search_field;
pub mod selector;
pub mod slider;
pub mod switch;
pub mod tabs;
pub mod text_area;
pub mod timing;
pub mod titlebar;
pub mod toggle;
pub mod tooltip;
pub mod video;
pub mod wallpaper_blur;
pub mod wave;
pub mod wheel;

/// A registry holding every widget that follows the component contract.
pub fn standard_registry() -> component::Registry {
    let mut registry = component::Registry::new();
    registry.register(slider::SliderComponent);
    registry.register(chart::ChartComponent { sparkline: false });
    registry.register(chart::ChartComponent { sparkline: true });
    registry.register(choice::CheckboxComponent);
    registry.register(dialog::DialogComponent);
    registry.register(choice::RadioGroupComponent);
    registry.register(toggle::ToggleComponent);
    registry.register(tooltip::TooltipComponent);
    registry.register(button::IconButtonComponent);
    registry.register(marquee::MarqueeComponent);
    registry.register(menu::MenuComponent);
    registry.register(primitives::ColumnComponent);
    registry.register(primitives::ItemComponent);
    registry.register(primitives::RectComponent);
    registry.register(primitives::RowComponent);
    registry.register(primitives::TextComponent);
    registry.register(switch::SwitchComponent);
    registry.register(tabs::TabsComponent);
    registry.register(dropdown::DropdownComponent);
    registry.register(popup_frame::PopupFrameComponent);
    registry.register(progress::ProgressBarComponent);
    registry.register(progress::SpinnerComponent);
    registry.register(screencopy::ScreencopyViewComponent);
    registry.register(scrollbar::ScrollBarComponent);
    registry.register(search_field::SearchFieldComponent);
    registry.register(selector::NumberSelectorComponent);
    registry.register(selector::TimeSelectorComponent);
    registry.register(text_area::TextAreaComponent);
    registry.register(titlebar::TitleBarComponent);
    registry.register(video::VideoComponent);
    registry.register(wallpaper_blur::WallpaperBlurComponent);
    registry.register(wave::WaveSeekComponent);
    registry.register(wave::FluidWaveComponent);
    registry
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_standard_registry_lists_its_components_sorted() {
        assert_eq!(
            super::standard_registry().names(),
            vec![
                "Chart",
                "Checkbox",
                "Column",
                "Dialog",
                "Dropdown",
                "FluidWave",
                "IconButton",
                "Item",
                "Marquee",
                "Menu",
                "NumberSelector",
                "PopupFrame",
                "ProgressBar",
                "RadioGroup",
                "Rect",
                "Row",
                "ScreencopyView",
                "ScrollBar",
                "SearchField",
                "Slider",
                "Sparkline",
                "Spinner",
                "Switch",
                "Tabs",
                "Text",
                "TextArea",
                "TimeSelector",
                "TitleBar",
                "Toggle",
                "Tooltip",
                "Video",
                "WallpaperBlur",
                "WaveSeek"
            ]
        );
    }
}
