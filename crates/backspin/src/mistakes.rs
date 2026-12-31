//! What the compiler refuses in a component before the add-on ever runs. Each mistake stands under
//! the same code without it, so nothing else in it can be what is refused.

/// Whoever uses a component gives every input.
///
/// ```
/// use backspin::prelude::*;
///
/// #[component]
/// struct NoteRow {
///     words: String,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         text(&self.words)
///     }
/// }
///
/// let row = || NoteRow::new("Smoke late").into_view();
/// ```
///
/// ```compile_fail,E0061
/// use backspin::prelude::*;
///
/// #[component]
/// struct NoteRow {
///     words: String,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         text(&self.words)
///     }
/// }
///
/// let row = || NoteRow::new().into_view();
/// ```
struct AnInputIsMissing;

/// A handler takes what the output brings.
///
/// ```
/// use backspin::prelude::*;
///
/// #[component]
/// struct NoteRow {
///     on_save: Output<String>,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         button("Save").on_click(Self::save)
///     }
/// }
///
/// impl NoteRow {
///     fn save(&self) {
///         self.on_save.send("Smoke late".to_owned());
///     }
/// }
///
/// struct Coach;
///
/// impl Coach {
///     fn notes(&self) -> View {
///         NoteRow::new().on_save(Self::change_note).into_view()
///     }
///
///     fn change_note(&self, words: String) {}
/// }
/// ```
///
/// ```compile_fail,E0277
/// use backspin::prelude::*;
///
/// #[component]
/// struct NoteRow {
///     on_save: Output<String>,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         button("Save").on_click(Self::save)
///     }
/// }
///
/// impl NoteRow {
///     fn save(&self) {
///         self.on_save.send("Smoke late".to_owned());
///     }
/// }
///
/// struct Coach;
///
/// impl Coach {
///     fn notes(&self) -> View {
///         NoteRow::new().on_save(Self::delete_note).into_view()
///     }
///
///     fn delete_note(&self, id: u32) {}
/// }
/// ```
struct AHandlerTakesSomethingElse;

/// `#[component]` makes a struct one that can stand in a view.
///
/// ```
/// use backspin::prelude::*;
///
/// #[component]
/// struct NoteRow {
///     words: String,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         text(&self.words)
///     }
/// }
///
/// let rows = || column(NoteRow::new("Smoke late"));
/// ```
///
/// ```compile_fail,E0277
/// use backspin::prelude::*;
///
/// struct NoteRow {
///     words: String,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         text(&self.words)
///     }
/// }
///
/// let rows = || column(NoteRow { words: "Smoke late".to_owned() });
/// ```
struct TheAttributeIsMissing;

/// What a component is given can be copied: the same description can stand in two views.
///
/// ```
/// use backspin::prelude::*;
///
/// #[derive(Clone)]
/// struct Note {
///     words: String,
/// }
///
/// #[component]
/// struct NoteRow {
///     note: Note,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         text(&self.note.words)
///     }
/// }
/// ```
///
/// ```compile_fail,E0277
/// use backspin::prelude::*;
///
/// struct Note {
///     words: String,
/// }
///
/// #[component]
/// struct NoteRow {
///     note: Note,
/// }
///
/// impl Component for NoteRow {
///     fn view(&self) -> View {
///         text(&self.note.words)
///     }
/// }
/// ```
struct AnInputIsNoCopy;

/// A `Binding` leads to the value itself. What `get` brings is a copy, which nobody would see change.
///
/// ```
/// use backspin::prelude::*;
///
/// #[component]
/// struct Volume {
///     volume: Binding<f64>,
/// }
///
/// impl Component for Volume {
///     fn view(&self) -> View {
///         slider(&self.volume, 0.0..=1.0).into_view()
///     }
/// }
///
/// fn volume(volume: &State<f64>) -> View {
///     Volume::new(volume).into_view()
/// }
/// ```
///
/// ```compile_fail,E0277
/// use backspin::prelude::*;
///
/// #[component]
/// struct Volume {
///     volume: Binding<f64>,
/// }
///
/// impl Component for Volume {
///     fn view(&self) -> View {
///         slider(&self.volume, 0.0..=1.0).into_view()
///     }
/// }
///
/// fn volume(volume: &State<f64>) -> View {
///     Volume::new(&volume.get()).into_view()
/// }
/// ```
struct ABindingToACopy;
