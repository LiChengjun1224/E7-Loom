use super::*;

// ---------------------------------------------------------------------
// 控件 1：悬停六点手柄 + 卡片真实跟手拖拽 + 其余卡片 60fps 平滑避让补位
// ---------------------------------------------------------------------

struct ActiveDrag {
    from_idx: usize,
    grab_offset_y: f32,
    cursor_y: f32,
    target_idx: usize,
    offsets: Vec<f32>,
    last_tick: Instant,
}

#[derive(Default)]
struct DragListState {
    hovered: Option<usize>,
    hover_grip: bool,
    pressed: Option<(usize, Point, bool)>,
    dragging: Option<ActiveDrag>,
}

pub(super) struct DragCardList<'a> {
    items: Vec<Element<'a, Message>>,
    ids: Vec<String>,
    can_reorder: bool,
    editing_prio: bool,
    spacing: f32,
}

impl<'a> DragCardList<'a> {
    pub(super) fn new(
        items: Vec<Element<'a, Message>>,
        ids: Vec<String>,
        can_reorder: bool,
        editing_prio: bool,
    ) -> Self {
        Self {
            items,
            ids,
            can_reorder,
            editing_prio,
            spacing: CARD_GAP,
        }
    }

    fn card_at(layout: Layout<'_>, pos: Point) -> Option<(usize, Rectangle)> {
        for (idx, child) in layout.children().enumerate() {
            let bounds = child.bounds();
            if bounds.contains(pos) {
                return Some((idx, bounds));
            }
        }
        None
    }

    /// 拖拽态的光标位置更新：Levitating 光标同样携带位置（land 还原），避免越出列表边界后卡住。
    fn sync_cursor(drag: &mut ActiveDrag, child_bounds: &[Rectangle], cursor: mouse::Cursor) {
        if let Some(position) = cursor.land().position() {
            drag.cursor_y = position.y;
            let dragged_h = child_bounds.get(drag.from_idx).map_or(58.0, |b| b.height);
            let dragged_center = (drag.cursor_y - drag.grab_offset_y) + dragged_h * 0.5;
            drag.target_idx = Self::target_index(child_bounds, dragged_center);
        }
    }

    /// 计算一次重绘期间的自动滚动增量，并推进卡片避让动画。
    ///
    /// `drag.cursor_y` 与 `viewport` 使用同一坐标系（scrollable 传给子组件的坐标，均含滚动平移）；
    /// `content` 是 `layout.bounds()`，包含不含滚动偏移的内容顶部屏幕 y，因此内容底边必须加 `content.y`。
    /// 返回 `(scroll_dy, moving)`；同时按滚动后的位置重算插入目标并推进其余卡片避让动画。
    fn autoscroll_step(
        child_bounds: &[Rectangle],
        drag: &mut ActiveDrag,
        viewport: &iced::Rectangle,
        content: iced::Rectangle,
        spacing: f32,
        dt: f32,
    ) -> (f32, bool) {
        let (vp_top, vp_bottom) = (viewport.y, viewport.y + viewport.height);
        let (content_top, content_bottom) = (content.y, content.y + content.height);
        let edge_zone = 56.0_f32;
        let max_speed = 460.0_f32;
        let mut scroll_dy = 0.0_f32;
        if drag.cursor_y < vp_top + edge_zone && vp_top > content_top + 0.5 {
            let ratio = 1.0 - ((drag.cursor_y - vp_top).max(0.0) / edge_zone).clamp(0.0, 1.0);
            scroll_dy = -(max_speed * ratio.max(0.18) * dt).min(vp_top - content_top);
        } else if drag.cursor_y > vp_bottom - edge_zone && vp_bottom < content_bottom - 0.5 {
            let ratio = 1.0 - ((vp_bottom - drag.cursor_y).max(0.0) / edge_zone).clamp(0.0, 1.0);
            scroll_dy = (max_speed * ratio.max(0.18) * dt).min(content_bottom - vp_bottom);
        }

        let mut moving = false;
        if scroll_dy.abs() > 0.01 {
            drag.cursor_y = (drag.cursor_y + scroll_dy).clamp(content_top, content_bottom);
            let dragged_h = child_bounds.get(drag.from_idx).map_or(58.0, |b| b.height);
            let dragged_center = (drag.cursor_y - drag.grab_offset_y) + dragged_h * 0.5;
            drag.target_idx = Self::target_index(child_bounds, dragged_center);
            moving = true;
        }

        let pitch = child_bounds
            .get(drag.from_idx)
            .map_or(64.0, |b| b.height + spacing);
        let alpha = 1.0 - (-20.0 * dt).exp();
        for (i, offset) in drag.offsets.iter_mut().enumerate() {
            let desired = Self::desired_offset(drag.from_idx, drag.target_idx, i, pitch);
            let diff = desired - *offset;
            if diff.abs() > 0.35 {
                *offset += diff * alpha;
                moving = true;
            } else {
                *offset = desired;
            }
        }
        (scroll_dy, moving)
    }

    fn target_index(bounds: &[Rectangle], dragged_center_y: f32) -> usize {
        if bounds.is_empty() {
            return 0;
        }
        let mut idx = 0;
        for (i, b) in bounds.iter().enumerate() {
            if dragged_center_y > b.center_y() {
                idx = i;
            }
        }
        // 拖过最后一张中线时落到末位，拖到第一张中线之上时落到首位
        if dragged_center_y < bounds[0].center_y() {
            0
        } else {
            idx.min(bounds.len() - 1)
        }
    }

    fn desired_offset(from_idx: usize, target_idx: usize, i: usize, pitch: f32) -> f32 {
        if i == from_idx {
            0.0
        } else if from_idx < target_idx && i > from_idx && i <= target_idx {
            -pitch
        } else if from_idx > target_idx && i >= target_idx && i < from_idx {
            pitch
        } else {
            0.0
        }
    }
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for DragCardList<'a> {
    fn tag(&self) -> Tag {
        Tag::of::<DragListState>()
    }

    fn state(&self) -> TreeState {
        TreeState::new(DragListState::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.items
            .iter()
            .map(|el| Tree::new(el.as_widget()))
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.items);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max_w = limits.max().width;
        let inner_w = (max_w - 10.0).max(0.0);
        let child_limits =
            layout::Limits::new(Size::new(inner_w, 0.0), Size::new(inner_w, f32::INFINITY));
        let mut nodes = Vec::with_capacity(self.items.len());
        let mut y = 0.0f32;
        for (idx, (child, child_tree)) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .enumerate()
        {
            if idx > 0 {
                y += self.spacing;
            }
            let mut node = child
                .as_widget_mut()
                .layout(child_tree, renderer, &child_limits);
            node.move_to_mut(Point::new(0.0, y));
            y += node.size().height;
            nodes.push(node);
        }
        layout::Node::with_children(Size::new(max_w, y), nodes)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<DragListState>();
        let len = self.items.len();
        if state.hovered.is_some_and(|i| i >= len) {
            state.hovered = None;
            state.hover_grip = false;
        }
        if state.pressed.is_some_and(|(i, _, _)| i >= len) {
            state.pressed = None;
        }
        if state
            .dragging
            .as_ref()
            .is_some_and(|d| d.from_idx >= len || d.offsets.len() != len)
        {
            state.dragging = None;
        }

        let child_bounds: Vec<Rectangle> = layout.children().map(|c| c.bounds()).collect();

        // 1. 正在拖拽排序：使用 scroll 偏移后的 cursor.position()，确保卡片与光标 1:1 同步
        if let Some(drag) = state.dragging.as_mut() {
            match event {
                iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    Self::sync_cursor(drag, &child_bounds, cursor);
                    shell.capture_event();
                    shell.request_redraw();
                }
                iced::Event::Window(window::Event::RedrawRequested(now)) => {
                    Self::sync_cursor(drag, &child_bounds, cursor);
                    let dt = now
                        .saturating_duration_since(drag.last_tick)
                        .as_secs_f32()
                        .clamp(0.001, 0.05);
                    drag.last_tick = *now;

                    // viewport.y 与 cursor.position().y 在同一坐标系（均含滚动平移），
                    // 内容范围对应 [layout.bounds().y, layout.bounds().y + content_h]，
                    // 不能拿不含原点的 content_h 直接与 vp_bottom 比较。
                    let (scroll_dy, moving) = Self::autoscroll_step(
                        &child_bounds,
                        drag,
                        viewport,
                        layout.bounds(),
                        self.spacing,
                        dt,
                    );
                    if scroll_dy.abs() > 0.01 {
                        shell.publish(msg(Command::AutoScroll(scroll_dy)));
                    }

                    if moving {
                        shell.request_redraw_at(window::RedrawRequest::NextFrame);
                    }
                }
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    let from_idx = drag.from_idx;
                    let target_idx = drag.target_idx;
                    state.dragging = None;
                    state.pressed = None;
                    if target_idx != from_idx
                        && let Some(id) = self.ids.get(from_idx)
                    {
                        shell.publish(msg(Command::ReorderHero(id.clone(), target_idx)));
                    }
                    shell.capture_event();
                    shell.request_redraw();
                }
                iced::Event::Window(window::Event::Unfocused)
                | iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                }) => {
                    state.dragging = None;
                    state.pressed = None;
                    shell.capture_event();
                    shell.request_redraw();
                }
                _ => {}
            }
            return;
        }

        // 2. 更新悬停状态与进入拖拽判断（必须用 cursor.position() 以扣掉 scrollable 滚动偏移）
        match event {
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let pos = cursor.land().position();
                let (next_hover, next_grip) = if cursor.is_over(*viewport)
                    && let Some(position) = pos
                {
                    Self::card_at(layout, position)
                        .map(|(idx, bounds)| (Some(idx), position.x <= bounds.x + GRIP_ZONE_WIDTH))
                        .unwrap_or((None, false))
                } else {
                    (None, false)
                };
                if next_hover != state.hovered || next_grip != state.hover_grip {
                    state.hovered = next_hover;
                    state.hover_grip = next_grip;
                    shell.request_redraw();
                }
                if let (Some((p_idx, start, on_grip)), Some(position)) = (state.pressed, pos) {
                    let threshold = if on_grip { 3.0 } else { 7.0 };
                    if self.can_reorder && (position.y - start.y).abs() > threshold {
                        let card_y = child_bounds.get(p_idx).map_or(start.y, |b| b.y);
                        let grab_offset_y = start.y - card_y;
                        let card_h = child_bounds.get(p_idx).map_or(58.0, |b| b.height);
                        let target_idx = Self::target_index(
                            &child_bounds,
                            (position.y - grab_offset_y) + card_h * 0.5,
                        );
                        state.pressed = None;
                        state.dragging = Some(ActiveDrag {
                            from_idx: p_idx,
                            grab_offset_y,
                            cursor_y: position.y,
                            target_idx,
                            offsets: vec![0.0; len],
                            last_tick: Instant::now(),
                        });
                        shell.capture_event();
                        shell.request_redraw_at(window::RedrawRequest::NextFrame);
                        return;
                    }
                }
            }
            iced::Event::Window(window::Event::Unfocused) => {
                if state.hovered.is_some() || state.hover_grip || state.pressed.is_some() {
                    state.hovered = None;
                    state.hover_grip = false;
                    state.pressed = None;
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse::Event::CursorLeft) => {
                if state.hovered.is_some() || state.hover_grip {
                    state.hovered = None;
                    state.hover_grip = false;
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some((p_idx, _, on_grip)) = state.pressed.take() {
                    let still_over = cursor.position().is_some_and(|pos| {
                        Self::card_at(layout, pos).is_some_and(|(idx, _)| idx == p_idx)
                    });
                    if still_over
                        && !on_grip
                        && let Some(id) = self.ids.get(p_idx)
                    {
                        shell.publish(msg(Command::OpenRefine(id.clone(), None)));
                    }
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
            }
            _ => {}
        }

        // 2.5 正在就地编辑序号时，按 Esc 取消编辑
        if self.editing_prio
            && matches!(
                event,
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                })
            )
        {
            shell.publish(msg(Command::CancelPrioEdit));
            shell.capture_event();
            return;
        }

        // 3. 优先派发给子控件（序号按钮/输入框、锁图标、未达标属性按钮、Tooltip）
        for ((child, child_tree), child_layout) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                child_tree,
                event,
                child_layout,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }

        // 4. 未被子按钮截获的左键按下：
        // 若正在编辑序号，点空白处或列表外都提交并收起（列表外不截获事件，避免挡住工具栏按钮）；
        // 否则记录卡片按压（点击开精调 / 拖曳调序）。
        if matches!(
            event,
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) && !shell.is_event_captured()
        {
            if self.editing_prio {
                shell.publish(msg(Command::CommitPrioEdit));
                if cursor.is_over(*viewport) {
                    shell.capture_event();
                }
                return;
            }
            if cursor.is_over(*viewport)
                && let Some(pos) = cursor.position()
                && let Some((idx, bounds)) = Self::card_at(layout, pos)
            {
                let on_grip = self.can_reorder && pos.x <= bounds.x + GRIP_ZONE_WIDTH;
                state.pressed = Some((idx, pos, on_grip));
                shell.capture_event();
                shell.request_redraw();
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<DragListState>();
        let layouts: Vec<Layout<'_>> = layout.children().collect();
        let child_bounds: Vec<Rectangle> = layouts.iter().map(|l| l.bounds()).collect();

        let draw_grip = |renderer: &mut iced::Renderer, bounds: Rectangle, color: iced::Color| {
            let dot = 2.5_f32;
            let gap_x = 4.5_f32;
            let gap_y = 5.0_f32;
            // 位于左状态条（x+5..x+8）与序号（x+27）之间，三者互不遮挡
            let start_x = bounds.x + 12.0;
            let start_y = bounds.center_y() - gap_y - dot * 0.5;
            for r in 0..3 {
                for c in 0..2 {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: Rectangle::new(
                                Point::new(start_x + c as f32 * gap_x, start_y + r as f32 * gap_y),
                                Size::new(dot, dot),
                            ),
                            border: iced::Border {
                                radius: (dot * 0.5).into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        color,
                    );
                }
            }
        };

        // 拖拽中：先画目标空槽占位 + 其余避让/补位的卡片，最后在顶层画跟手移动的卡片
        if let Some(drag) = &state.dragging {
            if let Some(&slot_b) = child_bounds.get(drag.target_idx) {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: slot_b,
                        border: iced::Border {
                            color: epic::GOLD.scale_alpha(0.32),
                            width: 1.0,
                            radius: epic::RADIUS_CARD.into(),
                        },
                        ..Default::default()
                    },
                    epic::WELL.scale_alpha(0.75),
                );
            }

            for (i, ((child, child_tree), child_layout)) in self
                .items
                .iter()
                .zip(tree.children.iter())
                .zip(layouts.iter().copied())
                .enumerate()
            {
                if i == drag.from_idx {
                    continue;
                }
                let dy = drag.offsets.get(i).copied().unwrap_or(0.0);
                if dy.abs() < 0.01 {
                    child.as_widget().draw(
                        child_tree,
                        renderer,
                        theme,
                        style,
                        child_layout,
                        mouse::Cursor::Unavailable,
                        viewport,
                    );
                } else {
                    let local_vp = *viewport - Vector::new(0.0, dy);
                    renderer.with_transformation(Transformation::translate(0.0, dy), |renderer| {
                        child.as_widget().draw(
                            child_tree,
                            renderer,
                            theme,
                            style,
                            child_layout,
                            mouse::Cursor::Unavailable,
                            &local_vp,
                        );
                    });
                }
            }

            if let (Some(child), Some(child_tree), Some(&orig_b), Some(&child_layout)) = (
                self.items.get(drag.from_idx),
                tree.children.get(drag.from_idx),
                child_bounds.get(drag.from_idx),
                layouts.get(drag.from_idx),
            ) {
                let first_y = child_bounds.first().map_or(0.0, |b| b.y);
                let last_y = child_bounds.last().map_or(orig_b.y, |b| b.y);
                let clamped_y =
                    (drag.cursor_y - drag.grab_offset_y).clamp(first_y - 6.0, last_y + 6.0);
                let dy = clamped_y - orig_b.y;
                let local_vp = *viewport - Vector::new(0.0, dy);
                renderer.with_layer(*viewport, |renderer| {
                    renderer.with_transformation(Transformation::translate(0.0, dy), |renderer| {
                        child.as_widget().draw(
                            child_tree,
                            renderer,
                            theme,
                            style,
                            child_layout,
                            mouse::Cursor::Unavailable,
                            &local_vp,
                        );
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: orig_b,
                                border: iced::Border {
                                    color: epic::GOLD.scale_alpha(0.85),
                                    width: 1.5,
                                    radius: epic::RADIUS_CARD.into(),
                                },
                                ..Default::default()
                            },
                            epic::GOLD.scale_alpha(0.06),
                        );
                        draw_grip(renderer, orig_b, epic::GOLD);
                    });
                });
            }
            return;
        }

        // 非拖拽态：正常绘制所有卡片，仅在悬停卡片左边缘绘制六点拖动手柄与柔和亮边
        for ((child, child_tree), child_layout) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layouts.iter().copied())
        {
            child.as_widget().draw(
                child_tree,
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                viewport,
            );
        }

        if let Some(hi) = state.hovered
            && let Some(&b) = child_bounds.get(hi)
        {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: b,
                    border: iced::Border {
                        color: epic::GOLD.scale_alpha(0.42),
                        width: 1.0,
                        radius: epic::RADIUS_CARD.into(),
                    },
                    ..Default::default()
                },
                iced::Color::TRANSPARENT,
            );
            if self.can_reorder {
                let color = if state.hover_grip {
                    epic::GOLD
                } else {
                    epic::MUTED.scale_alpha(0.75)
                };
                draw_grip(renderer, b, color);
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<DragListState>();
        if state.dragging.is_some() {
            return mouse::Interaction::Grabbing;
        }
        for ((child, child_tree), child_layout) in self
            .items
            .iter()
            .zip(tree.children.iter())
            .zip(layout.children())
        {
            let interaction = child.as_widget().mouse_interaction(
                child_tree,
                child_layout,
                cursor,
                viewport,
                renderer,
            );
            if interaction != mouse::Interaction::None {
                return interaction;
            }
        }
        if state.hovered.is_some() {
            if self.can_reorder && state.hover_grip {
                mouse::Interaction::Grab
            } else {
                mouse::Interaction::Pointer
            }
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        for ((child, child_tree), child_layout) in self
            .items
            .iter_mut()
            .zip(tree.children.iter_mut())
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(child_tree, child_layout, renderer, operation);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        if tree
            .state
            .downcast_ref::<DragListState>()
            .dragging
            .is_some()
        {
            return None;
        }
        overlay::from_children(
            &mut self.items,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

// ---------------------------------------------------------------------
// 控件 2：锚定式「+ 条件」浮层（不挤压主页面布局，内部可切换标签与输入）
// ---------------------------------------------------------------------

pub(super) struct ConditionPopover<'a> {
    trigger: Element<'a, Message>,
    open: bool,
    menu: Option<Element<'a, Message>>,
    menu_width: f32,
}

impl<'a> ConditionPopover<'a> {
    pub(super) fn new(
        trigger: impl Into<Element<'a, Message>>,
        open: bool,
        menu: Option<Element<'a, Message>>,
        menu_width: f32,
    ) -> Self {
        Self {
            trigger: trigger.into(),
            open,
            menu,
            menu_width,
        }
    }
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for ConditionPopover<'a> {
    fn children(&self) -> Vec<Tree> {
        let mut trees = vec![Tree::new(self.trigger.as_widget())];
        if let Some(menu) = &self.menu {
            trees.push(Tree::new(menu.as_widget()));
        } else {
            trees.push(Tree::empty());
        }
        trees
    }

    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(self.trigger.as_widget());
        if let Some(menu) = &self.menu {
            tree.children[1].diff(menu.as_widget());
        } else {
            tree.children[1] = Tree::empty();
        }
    }

    fn size(&self) -> Size<Length> {
        self.trigger.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.trigger
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.trigger.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.trigger.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.trigger.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        if !self.open {
            return None;
        }
        let menu = self.menu.as_mut()?;
        Some(overlay::Element::new(Box::new(ConditionOverlay {
            menu,
            tree: &mut tree.children[1],
            trigger: layout.bounds() + translation,
            width: self.menu_width,
        })))
    }
}

pub(super) struct ConditionOverlay<'b, 'a> {
    pub(super) menu: &'b mut Element<'a, Message>,
    pub(super) tree: &'b mut Tree,
    pub(super) trigger: Rectangle,
    pub(super) width: f32,
}

impl Overlay<Message, iced::Theme, iced::Renderer> for ConditionOverlay<'_, '_> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let width = self.width.min((bounds.width - 24.0).max(260.0));
        let limits = layout::Limits::new(
            Size::ZERO,
            Size::new(width, (bounds.height - 24.0).max(120.0)),
        )
        .width(Length::Fixed(width));
        let node = self
            .menu
            .as_widget_mut()
            .layout(&mut *self.tree, renderer, &limits);
        let size = node.size();
        let left = self
            .trigger
            .x
            .min((bounds.width - size.width - 12.0).max(12.0))
            .max(12.0);
        let top = (self.trigger.y + self.trigger.height + 6.0)
            .min((bounds.height - size.height - 12.0).max(12.0));
        node.move_to(Point::new(left, top))
    }

    fn update(
        &mut self,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = layout.bounds();
        match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }) => {
                shell.publish(msg(Command::SetAddCondition(false)));
                shell.capture_event();
                return;
            }
            iced::Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle,
            )) => {
                if cursor.is_over(bounds) {
                    self.menu.as_widget_mut().update(
                        &mut *self.tree,
                        event,
                        layout,
                        cursor,
                        renderer,
                        clipboard,
                        shell,
                        &bounds,
                    );
                } else {
                    shell.publish(msg(Command::SetAddCondition(false)));
                }
                // 无论点击弹层内留白还是弹层外，都阻止鼠标按下穿透到底层卡片。
                shell.capture_event();
                return;
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left | mouse::Button::Right | mouse::Button::Middle,
            )) if cursor.is_over(bounds) => {
                self.menu.as_widget_mut().update(
                    &mut *self.tree,
                    event,
                    layout,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    &bounds,
                );
                shell.capture_event();
                return;
            }
            iced::Event::Mouse(mouse::Event::WheelScrolled { .. }) if cursor.is_over(bounds) => {
                self.menu.as_widget_mut().update(
                    &mut *self.tree,
                    event,
                    layout,
                    cursor,
                    renderer,
                    clipboard,
                    shell,
                    &bounds,
                );
                shell.capture_event();
                return;
            }
            _ => {}
        }
        self.menu.as_widget_mut().update(
            &mut *self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &bounds,
        );
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let interaction = self.menu.as_widget().mouse_interaction(
            &*self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        );
        // 阻止光标落在条件浮层上时透传到底层英雄行或 Tooltip。
        if interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            interaction
        }
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds().expand(1.0);
        renderer.with_layer(bounds, |renderer| {
            self.menu.as_widget().draw(
                &*self.tree,
                renderer,
                theme,
                style,
                layout,
                cursor,
                &bounds,
            );
        });
    }
}

// ---------------------------------------------------------------------
// 控件 3：长按一键重置的撤销按钮（短按单步撤销，长按 550ms 蓄力重置全部）
// ---------------------------------------------------------------------

#[derive(Default)]
struct HoldUndoState {
    pressed_at: Option<Instant>,
    progress: f32,
    fired_reset: bool,
}

pub(super) struct HoldUndoButton<'a> {
    content: Element<'a, Message>,
    on_undo: Message,
    on_reset_all: Message,
}

impl<'a> HoldUndoButton<'a> {
    pub(super) fn new(
        content: impl Into<Element<'a, Message>>,
        on_undo: Message,
        on_reset_all: Message,
    ) -> Self {
        Self {
            content: content.into(),
            on_undo,
            on_reset_all,
        }
    }
}

impl<'a> Widget<Message, iced::Theme, iced::Renderer> for HoldUndoButton<'a> {
    fn tag(&self) -> Tag {
        Tag::of::<HoldUndoState>()
    }

    fn state(&self) -> TreeState {
        TreeState::new(HoldUndoState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(self.content.as_widget());
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<HoldUndoState>();
        let bounds = layout.bounds();
        let over = cursor.is_over(bounds) && cursor.is_over(*viewport);

        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                state.pressed_at = Some(Instant::now());
                state.progress = 0.0;
                state.fired_reset = false;
                shell.capture_event();
                shell.request_redraw_at(window::RedrawRequest::NextFrame);
                return;
            }
            iced::Event::Window(window::Event::RedrawRequested(now)) => {
                if let Some(start) = state.pressed_at {
                    if !over {
                        state.pressed_at = None;
                        state.progress = 0.0;
                        shell.request_redraw();
                    } else {
                        let ms = now.saturating_duration_since(start).as_secs_f32() * 1000.0;
                        state.progress = (ms / HOLD_RESET_MS).clamp(0.0, 1.0);
                        if state.progress >= 1.0 && !state.fired_reset {
                            state.fired_reset = true;
                            state.pressed_at = None;
                            state.progress = 0.0;
                            shell.publish(self.on_reset_all.clone());
                            shell.request_redraw();
                        } else {
                            shell.request_redraw_at(window::RedrawRequest::NextFrame);
                        }
                    }
                }
            }
            iced::Event::Window(window::Event::Unfocused)
                if state.pressed_at.is_some() || state.progress > 0.0 =>
            {
                state.pressed_at = None;
                state.progress = 0.0;
                state.fired_reset = false;
                shell.request_redraw();
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed_at.is_some() => {
                if !over {
                    state.pressed_at = None;
                    state.progress = 0.0;
                    shell.request_redraw();
                }
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.pressed_at.is_some() || state.fired_reset =>
            {
                let was_holding = state.pressed_at.take().is_some();
                let fired = std::mem::take(&mut state.fired_reset);
                state.progress = 0.0;
                if was_holding && !fired && over {
                    shell.publish(self.on_undo.clone());
                }
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            _ => {}
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<HoldUndoState>();
        let bounds = layout.bounds();
        let hovered = cursor.is_over(bounds) && cursor.is_over(*viewport);
        let holding = state.pressed_at.is_some();

        // 按钮底色与边框
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: iced::Border {
                    color: if holding {
                        AMBER.scale_alpha(0.75)
                    } else if hovered {
                        epic::BORDER_HI
                    } else {
                        epic::BORDER
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            },
            if hovered || holding {
                iced::Color::from_rgb8(0x25, 0x2C, 0x37)
            } else {
                epic::SURFACE_HI
            },
        );

        // 长按蓄力进度填充（从左到右充能，提示松手前达到 100% 即一键重置）
        if state.progress > 0.01 {
            let fill_w = (bounds.width - 2.0) * state.progress;
            let fill_color = if state.progress > 0.72 {
                epic::RED.scale_alpha(0.32)
            } else {
                AMBER.scale_alpha(0.24)
            };
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle::new(
                        Point::new(bounds.x + 1.0, bounds.y + 1.0),
                        Size::new(fill_w.max(0.0), (bounds.height - 2.0).max(0.0)),
                    ),
                    border: iced::Border {
                        radius: 7.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                fill_color,
            );
        }

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) && cursor.is_over(*viewport) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }
}
