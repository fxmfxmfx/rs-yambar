use crate::{config::Color, modules::RenderModule};

#[derive(Debug, Clone, PartialEq)]
pub struct ItemLayout {
    pub module_id: usize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub text_width: i32,
    pub text_offset: i32,
    pub scale_x: f32,
    pub height: i32,
    pub text: String,
    pub foreground: Option<Color>,
    pub background: Option<Color>,
    pub rounded_background: Option<RoundedBackground>,
    pub underline: Option<Color>,
    pub alpha: f32,
    pub underline_size: i32,
    pub underline_inset: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundedBackground {
    pub x: i32,
    pub width: i32,
    pub radius: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarLayout {
    pub items: Vec<ItemLayout>,
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutMetrics {
    pub width: i32,
    pub height: i32,
    pub margin: i32,
    pub left_spacing: i32,
    pub center_spacing: i32,
    pub right_spacing: i32,
}

impl BarLayout {
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        self.items
            .iter()
            .find(|item| {
                x >= item.x && x < item.x + item.width && y >= item.y && y < item.y + item.height
            })
            .map(|item| item.module_id)
    }
}

pub fn compute_layout(
    left: &[RenderModule],
    center: &[RenderModule],
    right: &[RenderModule],
    metrics: LayoutMetrics,
    mut text_width: impl FnMut(&str) -> i32,
) -> BarLayout {
    let mut items = Vec::new();
    let mut x = metrics.margin;
    for (index, module) in left.iter().enumerate() {
        let width = push_module_items(&mut items, module, x, metrics.height, &mut text_width);
        x += width;
        if index + 1 != left.len() {
            x += module.spacing_after.unwrap_or(metrics.left_spacing);
        }
    }

    let center_modules = center
        .iter()
        .filter_map(|module| module_width(module, &mut text_width).map(|width| (module, width)))
        .collect::<Vec<_>>();
    let center_width = group_width(&center_modules, metrics.center_spacing);
    let mut x = metrics.width / 2 - center_width / 2;
    for (index, (module, width)) in center_modules.iter().enumerate() {
        let _ = push_module_items(&mut items, module, x, metrics.height, &mut text_width);
        x += *width;
        if index + 1 != center_modules.len() {
            x += module.spacing_after.unwrap_or(metrics.center_spacing);
        }
    }

    let right_modules = right
        .iter()
        .filter_map(|module| module_width(module, &mut text_width).map(|width| (module, width)))
        .collect::<Vec<_>>();
    let right_width = group_width(&right_modules, metrics.right_spacing);
    let mut x = metrics.width - metrics.margin - right_width;
    for (index, (module, width)) in right_modules.iter().enumerate() {
        let _ = push_module_items(&mut items, module, x, metrics.height, &mut text_width);
        x += *width;
        if index + 1 != right_modules.len() {
            x += module.spacing_after.unwrap_or(metrics.right_spacing);
        }
    }

    BarLayout { items }
}

fn module_width(module: &RenderModule, text_width: &mut impl FnMut(&str) -> i32) -> Option<i32> {
    if module.alpha <= 0.0 {
        return None;
    }
    let mut width = 0;
    let mut visible = false;
    for segment in &module.segments {
        let text = truncate_text(segment.template.render(&module.tags), segment.max_chars);
        if !text.is_empty() {
            visible = true;
            let content_width = scaled_width(text_width(&text), segment.scale_x);
            width += segment.width.unwrap_or(content_width).max(content_width);
        }
    }
    if visible {
        width += module.padding.unwrap_or(0).max(0) * 2;
    }
    (width > 0).then_some(width)
}

fn group_width(modules: &[(&RenderModule, i32)], default_spacing: i32) -> i32 {
    modules
        .iter()
        .enumerate()
        .map(|(index, (module, width))| {
            *width
                + if index + 1 != modules.len() {
                    module.spacing_after.unwrap_or(default_spacing)
                } else {
                    0
                }
        })
        .sum()
}

fn push_module_items(
    items: &mut Vec<ItemLayout>,
    module: &RenderModule,
    mut x: i32,
    height: i32,
    text_width: &mut impl FnMut(&str) -> i32,
) -> i32 {
    if module.alpha <= 0.0 {
        return 0;
    }
    let start_x = x;
    let first_item = items.len();
    let padding = module.padding.unwrap_or(0).max(0);
    for segment in &module.segments {
        let text = truncate_text(segment.template.render(&module.tags), segment.max_chars);
        if text.is_empty() {
            continue;
        }
        let content_width = scaled_width(text_width(&text), segment.scale_x);
        let cell_width = segment.width.unwrap_or(content_width).max(content_width);
        let leading_padding = if items.len() == first_item {
            padding
        } else {
            0
        };
        let item_width = cell_width + leading_padding;
        items.push(ItemLayout {
            module_id: module.id,
            x,
            y: 0,
            width: item_width,
            text_width: content_width,
            text_offset: leading_padding + (cell_width - content_width) / 2,
            scale_x: segment_scale_x(segment.scale_x),
            height,
            text,
            foreground: segment.foreground,
            background: segment.background.or(module.background),
            rounded_background: None,
            underline: segment.underline.or(module.underline),
            alpha: module.alpha,
            underline_size: segment.underline_size.unwrap_or(2),
            underline_inset: segment.underline_inset.unwrap_or(0),
        });
        x += item_width;
    }
    if items.len() > first_item {
        items.last_mut().expect("visible module").width += padding;
        x += padding;
        if let Some(radius) = module.radius.filter(|radius| *radius > 0.0) {
            let bounds = RoundedBackground {
                x: start_x,
                width: x - start_x,
                radius,
            };
            let hover = module.hover_style();
            for item in &mut items[first_item..] {
                if item.background.is_some() || hover.background.is_some() || hover.lighten > 0 {
                    item.rounded_background = Some(bounds);
                }
            }
        }
    }
    x - start_x
}

fn truncate_text(text: String, max_chars: Option<usize>) -> String {
    let Some(max_chars) = max_chars else {
        return text;
    };
    if text.chars().count() <= max_chars {
        return text;
    }
    text.chars().take(max_chars).collect()
}

fn segment_scale_x(scale_x: Option<f32>) -> f32 {
    scale_x.unwrap_or(1.0).max(0.1)
}

fn scaled_width(width: i32, scale_x: Option<f32>) -> i32 {
    ((width as f32) * segment_scale_x(scale_x)).ceil() as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::PointerActionsConfig,
        modules::{RenderSegment, TagMap},
        template::Template,
    };

    fn module(id: usize, text: &str) -> RenderModule {
        RenderModule {
            id,
            segments: vec![RenderSegment {
                template: Template::parse(text).unwrap(),
                foreground: None,
                background: None,
                underline: None,
                max_chars: None,
                width: None,
                scale_x: None,
                underline_size: None,
                underline_inset: None,
            }],
            tags: TagMap::new(),
            actions: PointerActionsConfig::default(),
            is_foreign_toplevel: false,
            spacing_after: None,
            alpha: 1.0,
            background: None,
            underline: None,
            padding: None,
            radius: None,
            hover: Default::default(),
            hover_active: None,
            workspace_active: false,
        }
    }

    #[test]
    fn anchors_left_and_right_groups() {
        let layout = compute_layout(
            &[module(1, "A")],
            &[],
            &[module(2, "BB")],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 5,
                left_spacing: 2,
                center_spacing: 2,
                right_spacing: 2,
            },
            |text| text.len() as i32 * 10,
        );
        assert_eq!(layout.items[0].x, 5);
        assert_eq!(layout.items[1].x, 75);
    }

    #[test]
    fn hit_test_finds_item() {
        let layout = BarLayout {
            items: vec![ItemLayout {
                module_id: 9,
                x: 10,
                y: 0,
                width: 20,
                text_width: 20,
                text_offset: 0,
                scale_x: 1.0,
                height: 10,
                text: "x".to_string(),
                foreground: None,
                background: None,
                rounded_background: None,
                underline: None,
                alpha: 1.0,
                underline_size: 2,
                underline_inset: 0,
            }],
        };
        assert_eq!(layout.hit_test(15, 5), Some(9));
        assert_eq!(layout.hit_test(31, 5), None);
    }

    #[test]
    fn transparent_modules_do_not_take_layout_space() {
        let mut hidden = module(1, "A");
        hidden.alpha = 0.0;
        let layout = compute_layout(
            &[hidden],
            &[],
            &[module(2, "B")],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 5,
                left_spacing: 10,
                center_spacing: 10,
                right_spacing: 10,
            },
            |text| text.len() as i32 * 10,
        );
        assert_eq!(layout.items.len(), 1);
        assert_eq!(layout.items[0].module_id, 2);
        assert_eq!(layout.items[0].x, 85);
    }

    #[test]
    fn lays_out_segments_as_one_hit_testable_module() {
        let mut module = module(4, "A");
        module.segments.push(RenderSegment {
            template: Template::parse("B").unwrap(),
            foreground: None,
            background: None,
            underline: None,
            max_chars: None,
            width: None,
            scale_x: None,
            underline_size: None,
            underline_inset: None,
        });
        let layout = compute_layout(
            &[module],
            &[],
            &[],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 5,
                left_spacing: 2,
                center_spacing: 2,
                right_spacing: 2,
            },
            |text| text.len() as i32 * 10,
        );
        assert_eq!(layout.items.len(), 2);
        assert_eq!(layout.items[0].x, 5);
        assert_eq!(layout.items[1].x, 15);
        assert_eq!(layout.hit_test(16, 1), Some(4));
    }

    #[test]
    fn segments_do_not_add_extra_internal_padding() {
        let mut module = module(4, " ");
        module.segments.push(RenderSegment {
            template: Template::parse("12% ").unwrap(),
            foreground: None,
            background: None,
            underline: None,
            max_chars: None,
            width: None,
            scale_x: None,
            underline_size: None,
            underline_inset: None,
        });
        let layout = compute_layout(
            &[module],
            &[],
            &[],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 0,
                left_spacing: 0,
                center_spacing: 0,
                right_spacing: 0,
            },
            |text| text.chars().count() as i32,
        );
        assert_eq!(layout.items[0].width + layout.items[1].width, 6);
        assert_eq!(layout.items[1].x, layout.items[0].width);
    }

    #[test]
    fn uses_group_specific_spacing() {
        let layout = compute_layout(
            &[module(1, "A"), module(2, "B")],
            &[],
            &[],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 0,
                left_spacing: 4,
                center_spacing: 0,
                right_spacing: 0,
            },
            |text| text.len() as i32,
        );
        assert_eq!(layout.items[0].x, 0);
        assert_eq!(layout.items[1].x, 5);
    }

    #[test]
    fn keeps_cell_width_while_insetting_underline() {
        let mut module = module(4, "2");
        module.segments[0].width = Some(21);
        module.segments[0].underline = Some(Color::parse("#94a1e6ff").unwrap());
        module.segments[0].underline_inset = Some(3);
        let layout = compute_layout(
            &[module],
            &[],
            &[],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 0,
                left_spacing: 0,
                center_spacing: 0,
                right_spacing: 0,
            },
            |text| text.len() as i32 * 8,
        );
        assert_eq!(layout.items[0].width, 21);
        assert_eq!(layout.items[0].text_width, 8);
        assert_eq!(layout.items[0].underline_inset, 3);
    }

    #[test]
    fn styles_whole_module_without_padding_between_segments() {
        let background = Color::parse("#123456ff").unwrap();
        let underline = Color::parse("#abcdefFF").unwrap();
        let override_color = Color::parse("#987654ff").unwrap();
        let mut styled = module(4, "A");
        styled.background = Some(background);
        styled.underline = Some(underline);
        styled.padding = Some(3);
        styled.radius = Some(4.0);
        let mut second = styled.segments[0].clone();
        second.template = Template::parse("B").unwrap();
        second.background = Some(override_color);
        second.underline = Some(override_color);
        styled.segments.push(second);
        let mut hidden = styled.segments[0].clone();
        hidden.template = Template::parse("").unwrap();
        styled.segments.insert(0, hidden.clone());
        styled.segments.push(hidden);

        let layout = compute_layout(
            &[],
            &[],
            &[styled],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 5,
                left_spacing: 0,
                center_spacing: 0,
                right_spacing: 0,
            },
            |text| text.len() as i32 * 10,
        );

        let [first, second] = layout.items.as_slice() else {
            panic!("only two segments should be visible");
        };
        assert_eq!((first.x, first.width, first.text_offset), (69, 13, 3));
        assert_eq!((second.x, second.width, second.text_offset), (82, 13, 0));
        assert_eq!(first.background, Some(background));
        assert_eq!(first.underline, Some(underline));
        assert_eq!(second.background, Some(override_color));
        assert_eq!(second.underline, Some(override_color));
        let bounds = RoundedBackground {
            x: 69,
            width: 26,
            radius: 4.0,
        };
        assert_eq!(first.rounded_background, Some(bounds));
        assert_eq!(second.rounded_background, Some(bounds));
        assert_eq!(layout.hit_test(69, 10), Some(4));
        assert_eq!(layout.hit_test(94, 10), Some(4));
        assert_eq!(layout.hit_test(95, 10), None);
    }

    #[test]
    fn centers_fixed_width_and_padded_modules() {
        let mut styled = module(4, "A");
        styled.padding = Some(3);
        styled.segments[0].width = Some(20);
        let layout = compute_layout(
            &[],
            &[styled],
            &[],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 0,
                left_spacing: 0,
                center_spacing: 0,
                right_spacing: 0,
            },
            |text| text.len() as i32 * 10,
        );
        let item = &layout.items[0];
        assert_eq!((item.x, item.width, item.text_offset), (37, 26, 8));
        assert!(item.rounded_background.is_none());
    }

    #[test]
    fn empty_styled_module_does_not_take_padding_space() {
        let mut styled = module(4, "");
        styled.padding = Some(5);
        let layout = compute_layout(
            &[],
            &[],
            &[styled, module(5, "A")],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 0,
                left_spacing: 0,
                center_spacing: 0,
                right_spacing: 4,
            },
            |text| text.len() as i32 * 10,
        );
        assert_eq!(layout.items.len(), 1);
        assert_eq!(layout.items[0].x, 90);
    }

    #[test]
    fn applies_segment_scale_to_item_width() {
        let mut module = module(4, "abcd");
        module.segments[0].scale_x = Some(0.5);

        let layout = compute_layout(
            &[module],
            &[],
            &[],
            LayoutMetrics {
                width: 100,
                height: 20,
                margin: 0,
                left_spacing: 0,
                center_spacing: 0,
                right_spacing: 0,
            },
            |text| text.len() as i32 * 10,
        );

        assert_eq!(layout.items[0].text_width, 20);
        assert_eq!(layout.items[0].width, 20);
        assert_eq!(layout.items[0].scale_x, 0.5);
    }
}
