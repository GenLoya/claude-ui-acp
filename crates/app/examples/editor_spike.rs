use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowOptions, div,
};
use gpui_component::{
    Root,
    input::{Editor, EditorState},
};

struct Spike {
    editor: Entity<EditorState>,
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(Editor::new(&self.editor).h_full())
    }
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| file!().to_string());
    let text = std::fs::read_to_string(&path).expect("read file");
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        let window = cx.open_window(WindowOptions::default(), |window, cx| {
            let editor = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language("rust")
                    .default_value(text)
            });
            let view = cx.new(|_| Spike { editor });
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |_| {
            window.await.expect("open window");
        })
        .detach();
    });
}
