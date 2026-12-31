# For people who know Prism

You know most of this already. The names differ, and several steps are gone because there is nothing left to wire.

**Add-ons are written in Rust.** Each one runs in a sandbox of its own, so one that crashes or never ends takes nothing with it. The little Rust you need stands [at the end of this page](#the-rust-you-need).

**C# does not work yet.** In that sandbox every C# add-on brings the whole .NET runtime: in our trial 15 to 52 MB of memory each, against about 1 MB in Rust. What Backspin and an add-on tell each other belongs to no language, so nothing there stands in the way once the runtime is small enough.

| Prism and WPF | Here | What is different |
|---|---|---|
| `IModule.RegisterTypes`, `OnInitialized` | `Addon::setup` | One method. It also makes the package's description, so there is no manifest |
| `RegisterViewWithRegion("Side", typeof(X))` | `app.player_panel("X", Self::x)` | A view that returns `None` is not there at all. Each region is a method with the arguments that belong there; the editor lists them after `app.` |
| `prism:RegionManager.RegionName="Tips"` | `app.opens("tips")` and `region("tips")` in the view | Others fill it with `app.beside("your-add-on/tips", Self::view)` |
| `RegionContext` | `region("tips").about(&id)` | It arrives as a typed argument: `fn view(&self, id: MatchId) -> View` |
| The shell with its regions | `area::PLAYER`, `area::PLAYER_CONTROLS`, .. | Backspin's own window is made of regions too, and `app.beside(..)` adds to each ([regions.md](regions.md)) |
| `[ImportMany]` of MEF, an extension point | `#[point("yours.marks/1")]`, a line in a crate both sides use | `app.gives::<Marks>(Self::marks)` on one side, `gifts::<Marks>(&id)` in the view of the other. Values, not objects, so nobody holds on to an add-on that is gone ([regions.md](regions.md#values-instead-of-views)) |
| `region.RemoveAll()`, then a view of your own | `app.replace(area::PLAYER, "Coach", Self::player)` | One add-on has it at a time, and the next one gets it when that one is switched off. Your view can hold the parts of what it replaces: `region(area::PLAYER_PICTURE)` |
| A `RegionAdapter`, a `TabControl` as region | `region("tips").arrange(Arrange::Tabs)`, or a method of yours | It gets the titles of the parts and puts each where it goes ([regions.md](regions.md#how-the-others-stand)) |
| `region.Activate(view)` | `region("tips").arrange(Arrange::Tabs).tab(&self.tab)` | `self.tab.set(part.id().to_owned())` opens its tab; the state follows what the user picks |
| Menus and toolbars that modules merge | `.group(group::UPLOADS)`, `Group::named("friends", "Friends")` | Whoever says the same group is in it. Nobody makes the menu first, and one entry alone gets none ([places.md](places.md#what-belongs-together)) |
| A behaviour that puts something around a view | `app.wrap(area::PLAYER, "Banner", Self::banner)` | `original()` is what was there |
| A default view in a region | `region("tips").or(self.no_tips())` | It stands there until somebody replaces it |
| `[ObservableProperty]`, `INotifyPropertyChanged` | `State<T>` | Whoever reads it is drawn again. There is no name to raise and no binding path to mistype |
| `ObservableCollection<T>` | `State<Vec<T>>` | The view is a function of the list; only what changed is sent |
| A value in the user's settings file | `Saved<T>`, `SavedMap<T>` | Loaded at the first read, written at every change |
| `DelegateCommand`, `[RelayCommand]` | A method | `button("Send").on_click(Self::send)`; it can be `async` |
| `CommandParameter` | `Self::open.with(id)` | Typed: `fn open(&self, id: MatchId)` |
| `CanExecute` | `.disabled("Pick a clip first")` | You say why, and the user reads it |
| `IEventAggregator`, `PubSubEvent<T>` | `app.on(Self::clip_saved)`, `publish(..)` | A struct with `#[event("my-add-on/won")]`; it reaches other add-ons too |
| `IContainerProvider`, constructor injection | `inject::<Riot>()` | One instance for each add-on, made at its first use |
| An interface shared by modules | `#[interface("name/1")]` trait | `app.provide::<Tags>()` on one side, `Tags.add(..).await?` on the other |
| `[ModuleDependency("Riot")]` | `app.needs("riot", "1.2", "to show your notes there")` | It says what has to be there, not what loads first. Without it yours rests and the user reads why ([cookbook.md](cookbook.md#work-with-another-add-on)) |
| `<depends optional="true">` in a JetBrains plugin | `app.goes_with("riot", "1.2", "to ..")` | `app::has("riot")` asks whether it is there |
| `IDialogService.ShowDialog` | `sheet::open("Title", Phone::new(..))` | The content of a dialog is a component; closing it ends what it was doing |
| `UserControl` | A function that returns a `View`, or a `#[component]` | The struct has its values and handlers, so there is no view model to find ([components.md](components.md)) |
| `DependencyProperty` | A field of the component | `NoteRow::new(note)`. A two-way one is a `Binding`: `Team::new(&self.names)` |
| An event of a control, `RoutedEvent` | `on_save: Output<String>` | `.on_save(Self::change_note)`; it goes to whoever made the part, and no further |
| `Mode=TwoWay` | `volume: Binding<f64>` | `Volume::new(&self.volume)` |
| `INavigationService` | `app::open_clip(id)`, `app::open_page("week")`, `app::open(..)` for anything else | |
| `DataTemplate`, `Style`, `ResourceDictionary` | A method that returns a `View`, `.styled(tile)` with a `fn tile(style: Style) -> Style`, and a `Tone` | The theme belongs to the user. You say `Tone::Good`, not a colour |
| `Trigger`, `VisualStateManager` | `.when(Hover, \|style\| style.fill(Color::HOVER))` | One line on the view. States join with `&`, `\|` and `!`; the later line wins ([design.md](design.md#states)) |
| `Storyboard`, `DoubleAnimation` | `.eases(120)`, `clock(..)` | You say where it goes, the app runs there |
| `ControlTemplate`, `Thumb` | `range(..).face(..)`, `pressable(..)` | You bring the face. Pointer, keys, focus and screen reader are there |
| `Popup`, `IsOpen` | `.opens(&flag("menu"), view)` | The flag lives in the app, and Escape closes it |
| `ItemsControl` with a `Canvas`, `Path` | `drawing(..).area(..)` | A part of a drawing is clicked, hovered and named like a view |
| `Dispatcher.Invoke` | Nothing | An add-on is one thread, so there is no lock either. While you `await`, other handlers run: [change a value in one call](#no-await-between-get-and-set) |
| `throw new Exception(text)` | `bail!("No clip in this match")` | It ends the handler, and the user reads the line |
| `CancellationToken` | Nothing | Dropping work cancels it, and closing a sheet drops what it ran |
| `HttpClient` | `http::get(..).await?` | |
| `Moq`, a UI test runner | `TestApp::<Mine>::new()` | It clicks, types, answers requests and lets time pass, in milliseconds |

## Region adapters and behaviors

**An adapter** is a method that gets `&Parts` and returns a view: `.arrange(Self::two_columns)`. Tabs, a grid, a row and lines that fold are there already, as `Arrange::Tabs` and the others ([regions.md](regions.md#how-the-others-stand)). You register nothing, and there is no control type to adapt to.

**Behaviors have no class of their own.** What Prism does with one is a word on the region or on what stands in it:

| A behavior that | Here |
|---|---|
| fills a region with the views registered for it | The app does it, also when an add-on comes or goes |
| hands on the `RegionContext` | `.about(&id)`; everybody gets it as a typed argument |
| follows which view is active, or sets it | `.arrange(Arrange::Tabs).tab(&self.tab)` |
| sorts the views | `.order(..)` behind what you add; in your `arrange` method any order you like |
| runs when a view is added or removed | Your `arrange` method runs again, with the parts that are there now |
| shows a view only at times | `.when(Self::has_notes)` behind `app.beside(..)` |
| cleans up when the user leaves | `.on_close(..)` behind what you add in `setup` |
| puts something around every view | `part.view()` in your `arrange` method, with yours around it |

One thing does not go: an object that others hang on any region from outside. Whoever opens a region says how the others stand in it.

## The one habit to change

In WPF a view stays and properties change under it. Here the view is a method that is called again:

```rust
fn page(&self) -> View {
    let matches = self.matches.get();
    if matches.is_empty() {
        return empty(Icon::TROPHY, "No match yet", "Play one and it stands here.");
    }
    column(matches.iter().map(|this_match| self.line(this_match)).collect::<Vec<_>>())
}
```

An `if` replaces a visibility converter, a loop replaces an `ItemsControl`, and a method call or a [component](components.md) replaces a user control. The app compares the result with what stands there and keeps the scroll position, the focus and what is being typed.

## No `await` between `get` and `set`

After an `await` you are on the same thread, but other handlers have run. Whoever reads a value, waits and writes it back throws their changes away. `update` changes the value as it is now:

```rust
async fn load(&self) -> Result {
    let new: Vec<Match> = http::get("https://api.example.com/matches").await?.json()?;
    self.matches.update(|matches| matches.extend(new));
    Ok(())
}
```

Where a change can be refused, `try_update` hands you the error and leaves the value as it was:

```rust
fn take_note(&self, id: Id, note: String) -> Result {
    self.matches.try_update(|matches| {
        let this_match =
            matches.iter_mut().find(|other| other.id == id).context("This match is gone")?;
        this_match.note = Some(note);
        Ok(())
    })
}
```

## Debugging

A breakpoint works in a test, because there your add-on is an ordinary program. Open the folder of your add-on; in Backspin's own repository that is `addons`:

- **RustRover**: click beside a line of your handler, then choose Debug at the arrow beside the test.
- **VS Code** with the extensions rust-analyzer and CodeLLDB: click beside the line, then `Debug` above the test.

You can step on past an `await`; where the handler really has to wait, put a second breakpoint behind it. Nothing runs out while you stand still, because the time of a test passes only when the test says so.

In an `async` method the debugger may show your variables as empty. `dbg!(&clip.title);` prints one, and `cargo test -- --nocapture` shows it. In a method without `async` you see them in the debugger.

In the running Backspin there are no breakpoints. `info(format!("{} clips", clips.len()))` writes a line to the terminal where `cargo backspin dev` runs, and every error stands there with all that led to it.

## The Rust you need

- `&self` in every method. `State` and `Saved` change through a shared reference, so there is no `&mut` and nothing to lock.
- `clone()` when the compiler says a value was moved. For the small things in an add-on it costs nothing.
- `Option<T>` is `T?`, and `?` at the end of a call is "return the error if there is one".
- A `struct` with `#[data]` is a `record` that can be saved.
