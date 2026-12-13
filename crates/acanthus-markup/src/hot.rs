use crate::compile::build_seeded;
use crate::{Built, Component, Diagnostic, Document, Expr, ExprKind, Functions, Member, Scope, parse_all};
use acanthus_core::Color;
use acanthus_io::{IoError, Watch};
use acanthus_scene::{Anchors, Node, NodeId, Scene};
use acanthus_widgets::component::Registry;
use calloop::LoopHandle;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

/// An ACN file kept on screen and rebuilt whenever it changes.
///
/// A save that fails to parse or compile leaves the last good tree in place and shows a red band
/// with the first `file:line:col` error at the bottom of the parent; the next good save removes it.
pub struct Hot {
    path: PathBuf,
    registry: Rc<Registry>,
    functions: Rc<Functions>,
    globals: Rc<dyn Scope>,
    built: Option<Built>,
    last_doc: Option<Document>,
    last_subtree: bool,
    band: Option<NodeId>,
    dirty: Rc<Cell<bool>>,
    _watch: Option<Watch>,
}

impl Hot {
    /// A reloader for `path`; nothing is built until [`Hot::poll`] or [`Hot::reload`] runs.
    pub fn new(path: PathBuf, registry: Rc<Registry>, functions: Rc<Functions>, globals: Rc<dyn Scope>) -> Hot {
        Hot {
            path,
            registry,
            functions,
            globals,
            built: None,
            last_doc: None,
            last_subtree: false,
            band: None,
            dirty: Rc::new(Cell::new(true)),
            _watch: None,
        }
    }

    /// Starts watching the file on the event loop; a change makes the next [`Hot::poll`] reload.
    pub fn watch<D: 'static>(&mut self, handle: &LoopHandle<'static, D>) -> Result<(), IoError> {
        let dirty = self.dirty.clone();
        self._watch = Some(Watch::file(handle, &self.path, move |_| dirty.set(true))?);
        Ok(())
    }

    /// The tree currently on screen.
    pub fn built(&self) -> Option<&Built> {
        self.built.as_ref()
    }

    /// True when the most recent successful reload replaced only a single changed subtree instead of rebuilding the whole document.
    pub fn last_reload_was_subtree(&self) -> bool {
        self.last_subtree
    }

    /// Marks the file dirty so the next [`Hot::poll`] reloads it even if its mtime did not change.
    pub fn request_reload(&self) {
        self.dirty.set(true);
    }

    /// Reloads when the file changed since the last call (or was never built); `None` when it did not.
    pub fn poll(&mut self, scene: &mut Scene, parent: NodeId) -> Option<Result<(), Vec<Diagnostic>>> {
        self.dirty.get().then(|| self.reload(scene, parent))
    }

    /// Reads, parses and builds the file under `parent`, then swaps it for the previous tree. On any
    /// error the previous tree stays, the error band shows the first error and all errors are returned.
    pub fn reload(&mut self, scene: &mut Scene, parent: NodeId) -> Result<(), Vec<Diagnostic>> {
        self.dirty.set(false);
        let file = self.path.display().to_string();
        let src = match std::fs::read_to_string(&self.path) {
            Ok(src) => src,
            Err(e) => {
                return Err(self.fail(
                    scene,
                    parent,
                    &file,
                    "",
                    vec![Diagnostic::new(Default::default(), e.to_string())],
                ));
            }
        };
        let doc = match parse_all(&src) {
            Ok(doc) => doc,
            Err(errors) => return Err(self.fail(scene, parent, &file, &src, errors)),
        };
        if let Some(outcome) = self.try_subtree_reload(&doc, scene) {
            return match outcome {
                Ok(()) => {
                    self.last_doc = Some(doc);
                    self.last_subtree = true;
                    if let Some(band) = self.band.take() {
                        scene.remove(band);
                    }
                    Ok(())
                }
                Err(errors) => Err(self.fail(scene, parent, &file, &src, errors)),
            };
        }
        let seed = self.built.as_ref().map(|old| old.animated_values(scene)).unwrap_or_default();
        let result =
            build_seeded(&doc, &self.registry, self.functions.clone(), self.globals.clone(), scene, parent, &seed);
        match result {
            Ok(built) => {
                if let Some(old) = self.built.replace(built) {
                    if let Some(current) = &self.built {
                        old.carry_state_to(current);
                    }
                    scene.remove(old.root);
                }
                self.last_doc = Some(doc);
                self.last_subtree = false;
                if let Some(band) = self.band.take() {
                    scene.remove(band);
                }
                Ok(())
            }
            Err(errors) => Err(self.fail(scene, parent, &file, &src, errors)),
        }
    }

    fn try_subtree_reload(&mut self, new_doc: &Document, scene: &mut Scene) -> Option<Result<(), Vec<Diagnostic>>> {
        let old_doc = self.last_doc.as_ref()?;
        let built = self.built.as_mut()?;
        let (old_sub, new_sub) = find_changed_subtree(&old_doc.root, &new_doc.root)?;
        let target_id = component_id(old_sub)?;
        if component_id(new_sub)? != target_id {
            return None;
        }
        if has_property_or_repeater(old_sub) || has_property_or_repeater(new_sub) {
            return None;
        }
        let mut old_sub_ids = Vec::new();
        collect_ids(old_sub, &mut old_sub_ids);
        let mut new_sub_ids = Vec::new();
        collect_ids(new_sub, &mut new_sub_ids);

        let mut outside_refs = HashSet::new();
        collect_refs_outside(&old_doc.root, old_sub as *const Component, &mut outside_refs);
        if old_sub_ids.iter().any(|id| outside_refs.contains(id)) {
            return None;
        }

        let mut inside_refs = HashSet::new();
        collect_refs(new_sub, &mut inside_refs);
        let globals: HashSet<String> = self.globals.roots().into_iter().collect();
        if inside_refs.iter().any(|r| !new_sub_ids.iter().any(|id| id == r) && !globals.contains(r)) {
            return None;
        }

        let old_node = *built.ids.get(target_id)?;
        let parent_node = scene.get(old_node)?.parent()?;
        let child_index = scene.get(parent_node)?.children().iter().position(|&c| c == old_node)?;
        let old_nodes = collect_scene_nodes(scene, old_node);

        let seed = built.animated_values(scene);
        let sub_doc = Document { version: new_doc.version, root: new_sub.clone() };
        match build_seeded(
            &sub_doc,
            &self.registry,
            self.functions.clone(),
            self.globals.clone(),
            scene,
            parent_node,
            &seed,
        ) {
            Ok(sub_built) => {
                scene.move_child(parent_node, sub_built.root, child_index);
                built.adopt_subtree(&old_sub_ids, &old_nodes, sub_built);
                scene.remove(old_node);
                Some(Ok(()))
            }
            Err(errors) => Some(Err(errors)),
        }
    }

    fn fail(
        &mut self,
        scene: &mut Scene,
        parent: NodeId,
        file: &str,
        src: &str,
        errors: Vec<Diagnostic>,
    ) -> Vec<Diagnostic> {
        let (line, col) = errors[0].position(src);
        let text = format!("{file}:{line}:{col}: {}", errors[0].message);
        tracing::warn!("{text}");
        if let Some(band) = self.band.take() {
            scene.remove(band);
        }
        let edges = Anchors { left: Some(0.0), right: Some(0.0), bottom: Some(0.0), ..Anchors::default() };
        let band = scene.add(
            parent,
            Node::rect().color(Color::rgba(0.55, 0.08, 0.08, 0.95)).anchors(edges).height(40.0).z(10_000.0),
        );
        let inset = Anchors { left: Some(12.0), v_center: true, ..Anchors::default() };
        scene.add(band, Node::text(text).color(Color::WHITE).font_size(13.0).anchors(inset));
        self.band = Some(band);
        errors
    }
}

fn component_id(c: &Component) -> Option<&str> {
    c.members.iter().find_map(|m| match m {
        Member::Id(id, _) => Some(id.as_str()),
        _ => None,
    })
}

fn has_property_or_repeater(c: &Component) -> bool {
    if c.name == "Repeater" {
        return true;
    }
    c.members.iter().any(|m| match m {
        Member::Property(..) => true,
        Member::Child(child) => has_property_or_repeater(child),
        _ => false,
    })
}

fn collect_ids(c: &Component, out: &mut Vec<String>) {
    for m in &c.members {
        match m {
            Member::Id(id, _) => out.push(id.clone()),
            Member::Child(child) => collect_ids(child, out),
            _ => {}
        }
    }
}

fn collect_expr_refs(e: &Expr, out: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::Path(p) => {
            if let Some(root) = p.first() {
                out.insert(root.clone());
            }
        }
        ExprKind::List(items) | ExprKind::Call(_, _, items) => {
            for item in items {
                collect_expr_refs(item, out);
            }
        }
        ExprKind::Unary(_, a) => collect_expr_refs(a, out),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            collect_expr_refs(a, out);
            collect_expr_refs(b, out);
        }
        ExprKind::Ternary(a, b, c) => {
            collect_expr_refs(a, out);
            collect_expr_refs(b, out);
            collect_expr_refs(c, out);
        }
        ExprKind::Lit(_) => {}
    }
}

fn collect_refs(c: &Component, out: &mut HashSet<String>) {
    for m in &c.members {
        match m {
            Member::Property(_, _, e) | Member::Set(_, _, e) | Member::Handler(_, _, e) => collect_expr_refs(e, out),
            Member::Behavior(_, _, b) | Member::Child(b) => collect_refs(b, out),
            Member::Id(..) => {}
        }
    }
}

fn collect_refs_outside(c: &Component, skip: *const Component, out: &mut HashSet<String>) {
    if std::ptr::eq(c as *const Component, skip) {
        return;
    }
    for m in &c.members {
        match m {
            Member::Property(_, _, e) | Member::Set(_, _, e) | Member::Handler(_, _, e) => collect_expr_refs(e, out),
            Member::Behavior(_, _, b) => collect_refs(b, out),
            Member::Child(child) => collect_refs_outside(child, skip, out),
            Member::Id(..) => {}
        }
    }
}

fn collect_scene_nodes(scene: &Scene, root: NodeId) -> HashSet<NodeId> {
    let mut set = HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if set.insert(id)
            && let Some(node) = scene.get(id)
        {
            stack.extend_from_slice(node.children());
        }
    }
    set
}

fn same_expr(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Lit(x), ExprKind::Lit(y)) => x == y,
        (ExprKind::Path(x), ExprKind::Path(y)) => x == y,
        (ExprKind::List(x), ExprKind::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_expr(p, q)),
        (ExprKind::Unary(op1, x), ExprKind::Unary(op2, y)) => op1 == op2 && same_expr(x, y),
        (ExprKind::Binary(op1, l1, r1), ExprKind::Binary(op2, l2, r2)) => {
            op1 == op2 && same_expr(l1, l2) && same_expr(r1, r2)
        }
        (ExprKind::Ternary(c1, t1, f1), ExprKind::Ternary(c2, t2, f2)) => {
            same_expr(c1, c2) && same_expr(t1, t2) && same_expr(f1, f2)
        }
        (ExprKind::Call(n1, _, a1), ExprKind::Call(n2, _, a2)) => {
            n1 == n2 && a1.len() == a2.len() && a1.iter().zip(a2).all(|(p, q)| same_expr(p, q))
        }
        (ExprKind::Index(l1, i1), ExprKind::Index(l2, i2)) => same_expr(l1, l2) && same_expr(i1, i2),
        _ => false,
    }
}

fn same_non_child_member(a: &Member, b: &Member) -> bool {
    match (a, b) {
        (Member::Id(x, _), Member::Id(y, _)) => x == y,
        (Member::Property(n1, _, e1), Member::Property(n2, _, e2))
        | (Member::Set(n1, _, e1), Member::Set(n2, _, e2))
        | (Member::Handler(n1, _, e1), Member::Handler(n2, _, e2)) => n1 == n2 && same_expr(e1, e2),
        (Member::Behavior(n1, _, c1), Member::Behavior(n2, _, c2)) => n1 == n2 && same_component(c1, c2),
        _ => false,
    }
}

fn same_component(a: &Component, b: &Component) -> bool {
    if a.name != b.name || a.members.len() != b.members.len() {
        return false;
    }
    a.members.iter().zip(&b.members).all(|(x, y)| match (x, y) {
        (Member::Child(c1), Member::Child(c2)) => same_component(c1, c2),
        _ => same_non_child_member(x, y),
    })
}

fn find_changed_subtree<'a>(old: &'a Component, new: &'a Component) -> Option<(&'a Component, &'a Component)> {
    if old.name != new.name {
        return None;
    }
    let old_non_child: Vec<&Member> = old.members.iter().filter(|m| !matches!(m, Member::Child(_))).collect();
    let new_non_child: Vec<&Member> = new.members.iter().filter(|m| !matches!(m, Member::Child(_))).collect();
    if old_non_child.len() != new_non_child.len()
        || !old_non_child.iter().zip(&new_non_child).all(|(a, b)| same_non_child_member(a, b))
    {
        return None;
    }
    let old_children: Vec<&Component> = old
        .members
        .iter()
        .filter_map(|m| match m {
            Member::Child(c) => Some(c),
            _ => None,
        })
        .collect();
    let new_children: Vec<&Component> = new
        .members
        .iter()
        .filter_map(|m| match m {
            Member::Child(c) => Some(c),
            _ => None,
        })
        .collect();
    if old_children.len() != new_children.len() {
        return None;
    }
    let mut diff: Option<(&Component, &Component)> = None;
    for (oc, nc) in old_children.into_iter().zip(new_children) {
        if !same_component(oc, nc) {
            if diff.is_some() {
                return None;
            }
            diff = Some((oc, nc));
        }
    }
    let (oc, nc) = diff?;
    find_changed_subtree(oc, nc).or(Some((oc, nc)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use acanthus_core::Signal;
    use acanthus_scene::Fonts;
    use acanthus_widgets::component::{Component, Prop, PropSpec, Props};

    struct Box_;

    impl Component for Box_ {
        fn name(&self) -> &'static str {
            "Box"
        }

        fn props(&self) -> &'static [PropSpec] {
            const PROPS: &[PropSpec] =
                &[PropSpec::number("width", || Prop::number(1.0)), PropSpec::number("height", || Prop::number(2.0))];
            PROPS
        }

        fn build(&self, scene: &mut Scene, parent: NodeId, props: &Props) -> NodeId {
            scene.add(parent, Node::rect().width(props.number("width")).height(props.number("height")))
        }
    }

    struct None_;

    impl Scope for None_ {
        fn roots(&self) -> Vec<String> {
            Vec::new()
        }

        fn get(&self, _: &[String]) -> Option<crate::Value> {
            None
        }
    }

    fn rig(dir: &tempfile::TempDir, src: &str) -> (Hot, Scene, PathBuf) {
        let path = dir.path().join("a.acn");
        std::fs::write(&path, src).unwrap();
        let mut registry = Registry::new();
        registry.register(Box_);
        let hot = Hot::new(path.clone(), Rc::new(registry), Rc::new(Functions::standard()), Rc::new(None_));
        (hot, Scene::new(Fonts::new()), path)
    }

    fn width(scene: &Scene, hot: &Hot) -> f32 {
        scene.get(hot.built().unwrap().root).unwrap().width.clone().map_or(0.0, |s: Signal<f32>| s.get_untracked())
    }

    #[test]
    fn a_good_save_replaces_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let (mut hot, mut scene, path) = rig(&dir, "Box { width: 5 }");
        let root = scene.root();
        assert!(hot.poll(&mut scene, root).unwrap().is_ok());
        assert_eq!(width(&scene, &hot), 5.0);
        assert!(hot.poll(&mut scene, root).is_none());
        std::fs::write(&path, "Box { width: 9 }").unwrap();
        hot.reload(&mut scene, root).unwrap();
        assert_eq!(width(&scene, &hot), 9.0);
        assert_eq!(scene.get(root).unwrap().children().len(), 1);
    }

    #[test]
    fn a_broken_save_keeps_the_last_tree_and_shows_a_band() {
        let dir = tempfile::tempdir().unwrap();
        let (mut hot, mut scene, path) = rig(&dir, "Box { width: 5 }");
        let root = scene.root();
        hot.reload(&mut scene, root).unwrap();
        let before = hot.built().unwrap().root;
        std::fs::write(&path, "Box {\n widht: 9\n}").unwrap();
        let errors = hot.reload(&mut scene, root).unwrap_err();
        assert!(errors[0].message.contains("unknown property `widht`"));
        assert_eq!(hot.built().unwrap().root, before);
        assert_eq!(scene.get(root).unwrap().children().len(), 2);
        std::fs::write(&path, "Box { width: 7").unwrap();
        hot.reload(&mut scene, root).unwrap_err();
        assert_eq!(scene.get(root).unwrap().children().len(), 2);
        std::fs::write(&path, "Box { width: 7 }").unwrap();
        hot.reload(&mut scene, root).unwrap();
        assert_eq!(scene.get(root).unwrap().children().len(), 1);
        assert_eq!(width(&scene, &hot), 7.0);
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let (mut hot, mut scene, path) = rig(&dir, "Box {}");
        std::fs::remove_file(path).unwrap();
        let root = scene.root();
        assert!(hot.reload(&mut scene, root).is_err());
        assert!(hot.built().is_none());
    }

    #[test]
    fn state_of_a_same_id_node_survives_reload_until_markup_changes_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut hot, mut scene, path) = rig(&dir, "Box { id: card\nwidth: 5\nheight: 10 }");
        let root = scene.root();
        hot.reload(&mut scene, root).unwrap();
        scene.get(hot.built().unwrap().root).unwrap().width.clone().unwrap().set(14.0);
        std::fs::write(&path, "Box { id: card\nwidth: 5\nheight: 20 }").unwrap();
        hot.reload(&mut scene, root).unwrap();
        assert_eq!(width(&scene, &hot), 14.0);
        let height = scene.get(hot.built().unwrap().root).unwrap().height.clone().unwrap().get_untracked();
        assert_eq!(height, 20.0);
        std::fs::write(&path, "Box { id: card\nwidth: 5\nheight: 30 }").unwrap();
        hot.reload(&mut scene, root).unwrap();
        assert_eq!(width(&scene, &hot), 14.0);
        std::fs::write(&path, "Box { id: card\nwidth: 9\nheight: 30 }").unwrap();
        hot.reload(&mut scene, root).unwrap();
        assert_eq!(width(&scene, &hot), 9.0);
    }

    #[test]
    fn running_behavior_animations_continue_across_reload() {
        struct Global(Signal<f64>);
        impl Scope for Global {
            fn roots(&self) -> Vec<String> {
                vec!["target".into()]
            }
            fn get(&self, path: &[String]) -> Option<crate::Value> {
                (path == ["target"]).then(|| crate::Value::Number(self.0.get()))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.acn");
        let target = Signal::new(0.0);
        let src = "Box { id: card\nwidth: target\nheight: 10\nBehavior on width { Tween { duration: 100; easing: \"Linear\" } }\n}";
        std::fs::write(&path, src).unwrap();
        let mut registry = Registry::new();
        registry.register(Box_);
        let mut hot =
            Hot::new(path.clone(), Rc::new(registry), Rc::new(Functions::standard()), Rc::new(Global(target.clone())));
        let mut scene = Scene::new(Fonts::new());
        let root = scene.root();
        hot.reload(&mut scene, root).unwrap();
        target.set(10.0);
        acanthus_anim::tick(0.05);
        assert!((width(&scene, &hot) - 5.0).abs() < 1e-2);
        std::fs::write(
            &path,
            "Box { id: card\nwidth: target\nheight: 20\nBehavior on width { Tween { duration: 100; easing: \"Linear\" } }\n}",
        )
        .unwrap();
        hot.reload(&mut scene, root).unwrap();
        let after = width(&scene, &hot);
        assert!((after - 5.0).abs() < 1e-2, "expected mid-flight width ~5.0, got {after}");
        acanthus_anim::tick(0.05);
        let later = width(&scene, &hot);
        assert!(later > 7.0 && later < 8.0, "expected continued glide ~7.5, got {later}");
        acanthus_anim::tick(0.1);
        assert_eq!(width(&scene, &hot), 10.0);
    }

    #[test]
    fn editing_one_child_subtree_keeps_sibling_nodes_and_order_intact() {
        let dir = tempfile::tempdir().unwrap();
        let initial = "Box {\n  id: root\n  Box { id: keep_me; width: 10; height: 10 }\n  Box { id: edit_me; width: 20; height: 20 }\n}";
        let (mut hot, mut scene, path) = rig(&dir, initial);
        let root = scene.root();
        hot.reload(&mut scene, root).unwrap();
        assert!(!hot.last_reload_was_subtree());
        let root_node = hot.built().unwrap().root;
        let keep_before = hot.built().unwrap().ids["keep_me"];
        let edit_before = hot.built().unwrap().ids["edit_me"];

        let updated = "Box {\n  id: root\n  Box { id: keep_me; width: 10; height: 10 }\n  Box { id: edit_me; width: 55; height: 20 }\n}";
        std::fs::write(&path, updated).unwrap();
        hot.reload(&mut scene, root).unwrap();
        assert!(hot.last_reload_was_subtree());
        assert_eq!(hot.built().unwrap().root, root_node);
        assert_eq!(hot.built().unwrap().ids["keep_me"], keep_before);
        let edit_after = hot.built().unwrap().ids["edit_me"];
        assert_ne!(edit_after, edit_before);
        assert_eq!(scene.get(root_node).unwrap().children(), &[keep_before, edit_after]);
        assert_eq!(hot.built().unwrap().prop("edit_me", "width"), Some(crate::Value::Number(55.0)));

        let both = "Box {\n  id: root\n  Box { id: keep_me; width: 12; height: 10 }\n  Box { id: edit_me; width: 60; height: 20 }\n}";
        std::fs::write(&path, both).unwrap();
        hot.reload(&mut scene, root).unwrap();
        assert!(!hot.last_reload_was_subtree());
        assert_ne!(hot.built().unwrap().ids["keep_me"], keep_before);
        assert_eq!(hot.built().unwrap().prop("keep_me", "width"), Some(crate::Value::Number(12.0)));
    }
}
