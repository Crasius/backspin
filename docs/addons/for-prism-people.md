# For people who know Prism

You know most of this already. The names differ, and several steps are gone because there is nothing left to wire.

| Prism and WPF | Here | What is different |
|---|---|---|
| `IModule.RegisterTypes`, `OnInitialized` | `Addon::setup` | One method. It also makes the package's description, so there is no manifest |
| `RegisterViewWithRegion("Side", typeof(X))` | `app.player_panel("X", Self::x)` | A view that returns `None` is not there at all. Each region is a method with the arguments that belong there; the editor lists them after `app.` |
| `prism:RegionManager.RegionName="Tips"` | `app.opens("tips")` and `region("tips")` in the view | Others fill it with `app.region("your-add-on/tips", Self::view)` |
| `RegionContext` | `region("tips").about(&id)` | It arrives as a typed argument: `fn view(&self, id: MatchId) -> View` |
| `[ObservableProperty]`, `INotifyPropertyChanged` | `State<T>` | Whoever reads it is drawn again. There is no name to raise and no binding path to mistype |
| `ObservableCollection<T>` | `State<Vec<T>>` | The view is a function of the list; only what changed is sent |
| A value in the user's settings file | `Saved<T>`, `SavedMap<T>` | Loaded at the first read, written at every change |
| `DelegateCommand`, `[RelayCommand]` | A method | `button("Send").on_click(Self::send)`; it can be `async` |
| `CommandParameter` | `Self::open.with(id)` | Typed: `fn open(&self, id: MatchId)` |
| `CanExecute` | `.disabled("Pick a clip first")` | You say why, and the user reads it |
| `IEventAggregator`, `PubSubEvent<T>` | `app.on(Self::clip_saved)`, `publish(..)` | A struct with `#[event("my-add-on/won")]`; it reaches other add-ons too |
| `IContainerProvider`, constructor injection | `inject::<Riot>()` | One instance for each add-on, made at its first use |
| An interface shared by modules | `#[interface("name/1")]` trait | `app.provide::<Tags>()` on one side, `Tags.add(..).await?` on the other |
| `IDialogService.ShowDialog` | `sheet::open("Title", MySheet { .. })` | The sheet is a struct with a view; closing it ends what it was doing |
| `INavigationService` | `app::open_clip(id)`, `app::open_page("week")`, `app::open(..)` for anything else | |
| `DataTemplate`, `Style`, `ResourceDictionary` | A method that returns a `View`, and a `Tone` | The theme belongs to the user. You say `Tone::Good`, not a colour |
| `Dispatcher.Invoke` | Nothing | An add-on is one thread. After an `await` you are where you were |
| `CancellationToken` | Nothing | Dropping work cancels it, and closing a sheet drops what it ran |
| `HttpClient` | `http::get(..).await?` | |
| `Moq`, a UI test runner | `TestApp::<Mine>::new()` | It clicks, types, answers requests and lets time pass, in milliseconds |

## The one habit to change

In WPF a view stays and properties change under it. Here the view is a method that is called again:

```rust
fn page(&self) -> View {
    let matches = self.matches.get();
    if matches.is_empty() {
        return empty(Icon::TROPHY, "No match yet", "Play one and it stands here.");
    }
    column(matches.iter().map(|own| self.line(own)).collect::<Vec<_>>())
}
```

An `if` replaces a visibility converter, a loop replaces an `ItemsControl`, and a method call replaces a user control. The app compares the result with what stands there and keeps the scroll position, the focus and what is being typed.

## The Rust you need

- `&self` in every method. `State` and `Saved` change through a shared reference, so there is no `&mut` and nothing to lock.
- `clone()` when the compiler says a value was moved. For the small things in an add-on it costs nothing.
- `Option<T>` is `T?`, and `?` at the end of a call is "return the error if there is one".
- A `struct` with `#[data]` is a `record` that can be saved.
