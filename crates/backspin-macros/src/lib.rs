//! The macros of the SDK `backspin`. Each writes the lines nobody wants to write twice; what
//! they produce is ordinary Rust against the SDK's public items.

mod component;
mod event;
mod interface;
mod point;
mod settings;
mod words;

use proc_macro::TokenStream;

/// A struct of settings the app draws and keeps; see `backspin::settings`.
#[proc_macro_derive(Settings, attributes(setting))]
pub fn settings(input: TokenStream) -> TokenStream {
    done(syn::parse(input).and_then(|input| settings::derive(&input)))
}

/// An enum the user picks a variant of in the settings.
#[proc_macro_derive(Choices, attributes(choice))]
pub fn choices(input: TokenStream) -> TokenStream {
    done(syn::parse(input).and_then(|input| settings::derive_choices(&input)))
}

/// A part of a view with inputs, outputs and a state of its own; see `backspin::component`.
#[proc_macro_attribute]
pub fn component(says: TokenStream, input: TokenStream) -> TokenStream {
    let parsed = syn::parse::<syn::parse::Nothing>(says).and_then(|_| syn::parse(input));
    done(parsed.and_then(component::write))
}

/// A type that can be kept (`Saved`) or sent: `#[data] struct Round { won: bool }`.
///
/// It can then be copied, compared, printed, written and read. The attributes of `serde` work in
/// it; a field added later takes `#[serde(default)]`, so what was kept before still reads.
#[proc_macro_attribute]
pub fn data(_: TokenStream, input: TokenStream) -> TokenStream {
    done(syn::parse(input).and_then(|input| event::data(&input)))
}

/// Something an add-on knows about a clip, kept with it: `#[fact] struct Sent { at: Time }`. Its
/// name on the disk is the struct's own in small letters, or `#[fact("name")]`.
#[proc_macro_attribute]
pub fn fact(name: TokenStream, input: TokenStream) -> TokenStream {
    let parsed = syn::parse(name).and_then(|name| Ok((name, syn::parse(input)?)));
    done(parsed.and_then(|(name, input)| event::fact(name, &input)))
}

/// An event other add-ons can listen to: `#[event("league/match-ended")] struct MatchEnded { .. }`.
#[proc_macro_attribute]
pub fn event(topic: TokenStream, input: TokenStream) -> TokenStream {
    let parsed = syn::parse(topic).and_then(|topic| Ok((topic, syn::parse(input)?)));
    done(parsed.and_then(|(topic, input)| event::event(topic, &input)))
}

/// An interface between add-ons, from a trait; see `backspin::interface`.
#[proc_macro_attribute]
pub fn interface(name: TokenStream, input: TokenStream) -> TokenStream {
    let parsed = syn::parse(name).and_then(|name| Ok((name, syn::parse(input)?)));
    done(parsed.and_then(|(name, input)| interface::write(&name, &input)))
}

/// A place that takes values from other add-ons: `#[point("league-of-legends.match-marks/1")] pub
/// type MatchMarks = fn(MatchId) -> Vec<Mark>;`; see `backspin::point`.
#[proc_macro_attribute]
pub fn point(name: TokenStream, input: TokenStream) -> TokenStream {
    let parsed = syn::parse(name).and_then(|name| Ok((name, syn::parse(input)?)));
    done(parsed.and_then(|(name, input)| point::write(&name, &input)))
}

/// The words of a message in the user's language: `t!("save")`, `t!("sent", count, place = name)`.
/// The key and the values are compared with `locales/en.json` while it compiles; see
/// `backspin::words`.
#[proc_macro]
pub fn t(input: TokenStream) -> TokenStream {
    done(syn::parse(input).and_then(|call| words::t(&call)))
}

/// A message as the language files have it, its places still in it, for the app to fill: the words
/// of a layer (`backspin::contract::layer`) that name a key or an amount. `message!("cap.shown")`.
#[proc_macro]
pub fn message(input: TokenStream) -> TokenStream {
    done(syn::parse(input).and_then(|key| words::message(&key)))
}

/// A message without values by its name, for a table: `const TITLE: Text = text!("title");`.
#[proc_macro]
pub fn text(input: TokenStream) -> TokenStream {
    done(syn::parse(input).and_then(|key| words::text(&key)))
}

fn done(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(|error| error.to_compile_error()).into()
}
