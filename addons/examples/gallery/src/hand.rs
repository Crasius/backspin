//! What a hand does: controls of your own, clicks, drags, and more that opens.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(pressable, "Pressable"),
    specimen!(toggleable, "Toggleable"),
    specimen!(pickable, "Pickable"),
    specimen!(walk, "Walk"),
    specimen!(range, "Range"),
    specimen!(range_up, "A fader").of("range"),
    specimen!(point, "Point"),
    specimen!(clicks, "Every kind of click").of("on"),
    specimen!(drag, "Drag").of("Drag"),
    specimen!(hint, "Hint"),
    specimen!(tip, "Tip"),
    specimen!(opens, "Opens"),
    specimen!(opens_at, "Opens at a side"),
    specimen!(context_menu, "Menu on a right click").of("menu"),
    specimen!(entries, "Entries of a menu").of("entry"),
    specimen!(tools, "Tools of a line"),
    specimen!(on_rename, "Typed over"),
    specimen!(takes_order, "Cards in order"),
    specimen!(takes_items, "Into another column"),
    specimen!(refuses, "Refused, and why"),
    specimen!(drags_as, "Another picture in the hand"),
    specimen!(takes_clips, "Takes clips"),
    specimen!(flag, "Flag"),
    specimen!(value, "Value"),
    specimen!(place, "Place"),
    specimen!(pointer, "Pointer"),
    specimen!(local, "Local"),
    specimen!(scope, "Twice in one view").of("scope"),
    specimen!(colors, "A colour that follows"),
];

/// Controls with a face of your own.
impl Gallery {
    fn pressable(&self) -> View {
        let face = card(row((icon(Icon::PLAY), label("Play the last one"))));
        pressable("Play the last one", face)
            .when(Hover, |look| look.fill(Color::HOVER))
            .on_click(Self::save)
    }

    fn toggleable(&self) -> View<bool> {
        toggleable("Favourite", &self.is_on, icon(Icon::STAR).size(28.0).ink(Color::Faint))
            .when(Checked, |look| look.ink(Tone::Warning))
    }

    fn pickable(&self) -> View {
        let quality = |name: &str, is_picked: bool| {
            pickable(name, is_picked, card(name)).when(Checked, |look| look.edge(2.0, Tone::Accent))
        };
        row((quality("Fast", false), quality("Good", true)))
    }

    fn walk(&self) -> View {
        let day = |date: u32| {
            pickable(format!("{date} May"), date == 6, chip(date.to_string()))
                .when(Checked, |look| look.fill(Tone::Accent).ink(Color::ON_ACCENT))
        };
        walk(Walk::Both, grid(7, (1..=14).map(day).collect::<Vec<_>>()))
    }

    fn range(&self) -> View<f64> {
        range("Good moments", &self.volume, 0.0..=100.0).face(|level| {
            let line = |width: Length| column(()).width(width).height(6.0).corners(Corners::Round);
            let knob = column(()).size(18.0).corners(Corners::Round).fill(Color::INK);
            stack((
                line(share(1.0)).fill(Color::Line).at(0.0, 0.5),
                line(share(level.over(0.0, 1.0))).fill(Tone::Accent).at(0.0, 0.5),
                knob.at(level.over(0.0, 1.0), 0.5),
            ))
        })
    }

    fn range_up(&self) -> View<f64> {
        range("Voice", &self.volume, 0.0..=100.0).by(Turn::Up).face(|level| {
            let bar = column(()).width(24.0).height(share(level.over(0.0, 1.0)));
            stack(bar.fill(Tone::Good).at(0.0, 1.0)).width(24.0).height(120.0).fill(Color::Line)
        })
    }

    fn point(&self) -> View<[f64; 2]> {
        point("Aim", &self.aim, [0.0..=1.0, 0.0..=1.0]).face(|x, y| {
            let crosshair = icon(Icon::CROSSHAIR).size(24.0).ink(Tone::Accent);
            stack(crosshair.at(x.over(0.0, 1.0), y.over(0.0, 1.0)))
                .width(200.0)
                .height(120.0)
                .fill(Color::Surface)
        })
    }
}

/// Clicks, and what opens.
impl Gallery {
    fn clicks(&self) -> View {
        card("Click, Ctrl+click, double click, Delete")
            .on(Click, Self::save)
            .on(Click.ctrl(), Self::save)
            .on(DoubleClick, Self::save)
            .on(Key::DELETE, Self::save)
    }

    fn drag(&self) -> View {
        card(self.dragged.get()).on(Drag, Self::moved)
    }

    fn moved(&self, hand: HandAt) {
        let [right, down] = hand.total();
        self.dragged.set(format!("{right:.0} to the right, {down:.0} down"));
    }

    fn hint(&self) -> View {
        button("Send").hint("To the channel of your club").on_click(Self::save)
    }

    fn tip(&self) -> View {
        chip("Harbor").tip(column((heading("Harbor"), small("Won 9 of 14"))))
    }

    fn opens(&self) -> View {
        let is_open = flag("filter");
        let choices = column((check("Kills", &self.is_on), check("Deaths", &self.is_off)));
        button("Filter").opens(&is_open, choices).on_click(is_open.flip())
    }

    /// As the one above, at the side you say.
    fn opens_at(&self) -> View {
        let is_open = flag("result");
        let result = text("13 to 11 on Harbor");
        button("Result").opens_at(Side::Right, &is_open, result).on_click(is_open.flip())
    }

    /// Entries that open with a right click.
    fn context_menu(&self) -> View {
        card("Right click").menu([
            entry("Open", Self::save).key("Enter"),
            entry("Delete", Self::save).danger().key("Del"),
        ])
    }

    fn entries(&self) -> View {
        let plans = [entry("Every day", Self::save), entry("Every week", Self::save).checked(true)];
        menu(
            "Back up",
            [
                entry("Now", Self::save).icon(Icon::CLOUD).detail("12 GB"),
                Group::own("plan", "By itself").of(plans),
                separator(),
                entry("Stop", Self::save).danger().disabled("Nothing runs"),
            ],
        )
    }

    fn tools(&self) -> View {
        item("Aces", ())
            .tools(button("").icon(Icon::PLUS).quiet().hint("New inside").on_click(Self::save))
    }

    fn on_rename(&self) -> View {
        item("Aces", ()).on_rename(Self::typed)
    }
}

/// Drag and drop.
impl Gallery {
    fn takes_order(&self) -> View {
        column(each(["Harbor", "Old Mill", "Skyline"], ToString::to_string, |name| {
            card(name).drags(name).takes_order("Move here", Self::dropped.with(name.to_owned()))
        }))
    }

    fn takes_items(&self) -> View {
        let day = |name: &str, maps: &[&str]| {
            let cards: Vec<View> = maps.iter().map(|map| card(*map).drags(map)).collect();
            column((heading(name), cards))
                .grow()
                .takes_items(format!("Move to {name}"), Self::dropped.with(name.to_owned()))
                .when(DropOver, |look| look.fill(Color::HOVER))
        };
        row((day("Saturday", &["Harbor", "Skyline"]), day("Sunday", &["Old Mill"])))
            .align(Align::Stretch)
    }

    fn refuses(&self) -> View {
        let full_day = card("Sunday")
            .takes_items("Move to Sunday", Self::dropped.with("Sunday".to_owned()))
            .refuses(["harbor"], None, "Sunday is full")
            .when(DropRefused, |look| look.edge(1.0, Tone::Bad));
        row((chip("Harbor").drags("harbor"), full_day)).gap(Space::Large)
    }

    fn drags_as(&self) -> View {
        let result = card((title("Harbor"), text("Won with 13 to 11")));
        column((
            result.drags("harbor").drags_as(chip("Harbor")),
            divider().takes_items("Here", Self::dropped.with(String::new())),
        ))
    }

    fn takes_clips(&self) -> View {
        card("Drop clips here").takes_clips(|count| format!("Add {count} to the film"), Self::added)
    }
}

/// Values that live in the app.
impl Gallery {
    fn flag(&self) -> View {
        let is_open = flag("details");
        column((
            button("Details").on_click(is_open.flip()),
            text("Kills 14, assists 6").when(is_open.is_off(), Roomed::gone),
        ))
    }

    fn value(&self) -> View {
        let gain = value("gain", 40.0, 0.0..=100.0);
        column((kit::knob("Gain", &gain, 0.0..=100.0), text(gain.says("{} %"))))
            .align(Align::Center)
    }

    fn place(&self) -> View {
        let sun = place("sun", [0.7, 0.3], [0.0..=1.0, 0.0..=1.0]);
        let sky = point("Sun", &sun, [0.0..=1.0, 0.0..=1.0]).face(|x, y| {
            let sun = column(()).size(20.0).corners(Corners::Round).fill(Tone::Warning);
            stack(sun.at(x.over(0.0, 1.0), y.over(0.0, 1.0))).width(200.0).height(100.0)
        });
        column((sky.fill(Color::Surface), text(sun.y().says("{} down").decimals(1))))
    }

    fn pointer(&self) -> View {
        let days = ["Mon", "Tue", "Wed", "Thu", "Fri"];
        let pointer = pointer("kills").steps(days.len());
        stack((
            kit::spark([3.0, 8.0, 5.0, 9.0, 12.0]),
            column(())
                .width(1.0)
                .height(share(1.0))
                .fill(Color::INK)
                .at(pointer.x().over(0.0, 1.0), 0.0),
            text(pointer.names(days)).at(0.0, 0.0),
        ))
        .group("kills")
        .named("Kills a day")
    }

    fn local(&self) -> View {
        let count = local("count", 3);
        let label = format!("Seen {} times", count.get());
        button(label).on_click(move || count.update(|count| *count += 1))
    }

    fn scope(&self) -> View {
        let gain = || kit::knob("Gain", &value("gain", 40.0, 0.0..=100.0), 0.0..=100.0);
        row((scope("left", gain), scope("right", gain)))
    }

    fn colors(&self) -> View {
        let heat = value("heat", 85.0, 0.0..=100.0);
        let colors = heat.colors([(50.0, Tone::Good), (75.0, Tone::Warning), (100.0, Tone::Bad)]);
        label(heat.says("{} °C")).pad(Space::Medium).ink(Color::ON_ACCENT).fill(colors)
    }
}
