//! `#[component]`: what a struct's fields say of a part of a view, as a `new(..)` with its inputs and
//! a method for everything that can be left out.

use proc_macro2::{TokenStream, TokenTree};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{
    Attribute, Expr, ExprPath, Field, Fields, FieldsNamed, GenericArgument, Ident, ItemStruct,
    Macro, Meta, PathArguments, Type, Visibility, parse_quote,
};

/// What a field is, by the name of its type.
enum Role {
    /// `State<T>`: it begins with its default and stays with the component.
    State,
    /// `Memo<T>`: it begins empty and stays with the component.
    Memo,
    /// `Output<T>`: who listens gets this.
    Output(Type),
    /// `Option<T>`, or anything with a `#[default(..)]`: a method takes this.
    Optional(Type),
    Input,
}

struct Part {
    name: Ident,
    kind: Type,
    role: Role,
    default: Start,
    docs: Vec<Attribute>,
}

/// What a field begins with.
#[derive(Clone)]
enum Start {
    Unsaid,
    /// `#[default]`
    Default,
    /// `#[default(..)]`
    Is(Expr),
}

impl Part {
    fn is_remembered(&self) -> bool {
        matches!(self.role, Role::State | Role::Memo)
    }
}

pub(crate) fn write(mut input: ItemStruct) -> syn::Result<TokenStream> {
    let parts = parts(&mut input)?;
    let (name, visibility) = (&input.ident, &input.vis);
    let (impls, types, wheres) = input.generics.split_for_impl();
    let (new, methods) = (new(name, visibility, &parts), methods(visibility, &parts));
    let (another, begun) = (another(&parts), begun(&parts));
    let states: Vec<_> = parts.iter().filter(|part| part.is_remembered()).collect();
    let (names, kinds): (Vec<_>, Vec<_>) = states.iter().map(|own| (&own.name, &own.kind)).unzip();
    let places = (0..names.len()).map(syn::Index::from);
    let remembers = !states.is_empty();
    let memos = states.iter().filter(|own| matches!(own.role, Role::Memo)).map(|own| &own.name);
    let put_away = states.iter().map(|Part { name, role, .. }| {
        if matches!(role, Role::Memo) {
            quote! { ::core::default::Default::default() }
        } else {
            quote! { ::core::clone::Clone::clone(&self.#name) }
        }
    });
    Ok(quote! {
        #input

        #[allow(
            dead_code,
            unused_variables,
            clippy::redundant_clone,
            reason = "nobody has to use all that it offers, and what a default names is a copy already"
        )]
        impl #impls #name #types #wheres {
            #new
            #(#methods)*
        }

        #[allow(
            unused_variables,
            clippy::unused_unit,
            clippy::redundant_clone,
            reason = "it may remember nothing, and what a default names is a copy already"
        )]
        impl #impls ::backspin::component::Made for #name #types #wheres {
            const REMEMBERS: bool = #remembers;

            fn place(&self) -> &::backspin::component::Place {
                &self.place_in_view
            }

            fn place_mut(&mut self) -> &mut ::backspin::component::Place {
                &mut self.place_in_view
            }

            fn states(&self) -> ::std::rc::Rc<dyn ::core::any::Any> {
                ::std::rc::Rc::new((#(::core::clone::Clone::clone(&self.#names),)*))
            }

            fn states_to_put_away(&self) -> ::std::rc::Rc<dyn ::core::any::Any> {
                let states: (#(#kinds,)*) = (#(#put_away,)*);
                ::std::rc::Rc::new(states)
            }

            fn go_on_with(&mut self, states: &dyn ::core::any::Any) {
                let ::core::option::Option::Some(states) = states.downcast_ref::<(#(#kinds,)*)>()
                else {
                    return self.begin_anew();
                };
                #(self.#names = ::core::clone::Clone::clone(&states.#places);)*
            }

            fn begin_anew(&mut self) {
                #(#begun)*
            }

            fn retire_memos(&self) {
                #(self.#memos.retire();)*
            }

            #another
        }
    })
}

/// The fields as they were written; the struct has one more then.
fn parts(input: &mut ItemStruct) -> syn::Result<Vec<Part>> {
    if matches!(input.fields, Fields::Unit) {
        input.fields = Fields::Named(parse_quote!({}));
        input.semi_token = None;
    }
    let Fields::Named(FieldsNamed { named, .. }) = &mut input.fields else {
        return Err(syn::Error::new(input.fields.span(), "the fields of a component have names"));
    };
    let parts = named.iter_mut().map(part).collect::<syn::Result<_>>()?;
    named.push(parse_quote!(#[doc(hidden)] place_in_view: ::backspin::component::Place));
    Ok(parts)
}

fn part(field: &mut Field) -> syn::Result<Part> {
    let mut default = Start::Unsaid;
    for attribute in field.attrs.extract_if(.., |own| own.path().is_ident("default")) {
        default = match &attribute.meta {
            Meta::Path(_) => Start::Default,
            Meta::List(own) => Start::Is(own.parse_args()?),
            Meta::NameValue(own) => {
                return Err(syn::Error::new_spanned(own, "write it as `#[default(..)]`"));
            }
        };
    }
    let has_default = !matches!(default, Start::Unsaid);
    let kind = field.ty.clone();
    let role = match inside(&kind) {
        Some(("State", _)) => Role::State,
        Some(("Output", _)) if has_default => {
            return Err(syn::Error::new_spanned(field, "an `Output` begins without a listener"));
        }
        Some(("Memo", _)) if has_default => {
            return Err(syn::Error::new_spanned(field, "a `Memo` begins empty"));
        }
        Some(("Memo", _)) => Role::Memo,
        Some(("Output", value)) => Role::Output(value.unwrap_or_else(|| parse_quote!(()))),
        Some(("Option", Some(value))) => Role::Optional(value),
        _ if has_default => Role::Optional(kind.clone()),
        _ => Role::Input,
    };
    let name = field.ident.clone().unwrap_or_else(|| Ident::new("field", field.span()));
    if name == "id" && matches!(role, Role::Output(_) | Role::Optional(_)) {
        let text = "`.id(..)` says which component it is: give this field another name";
        return Err(syn::Error::new_spanned(name, text));
    }
    let docs = field.attrs.iter().filter(|own| own.path().is_ident("doc")).cloned().collect();
    Ok(Part { name, kind, role, default, docs })
}

/// `State` and `bool` of `backspin::State<bool>`; `Output` alone of `Output`.
fn inside(kind: &Type) -> Option<(&'static str, Option<Type>)> {
    let Type::Path(path) = kind else { return None };
    let last = path.path.segments.last()?;
    let known = ["State", "Memo", "Output", "Option", "Binding", "Vec", "String", "View"];
    let name = known.into_iter().find(|name| last.ident == name)?;
    let PathArguments::AngleBracketed(inside) = &last.arguments else { return Some((name, None)) };
    let value = inside.args.iter().find_map(|own| match own {
        GenericArgument::Type(own) => Some(own.clone()),
        _ => None,
    });
    Some((name, value))
}

/// What is asked for where a field of this type is given, and how it becomes one.
fn given(kind: &Type, name: &Ident) -> (TokenStream, TokenStream) {
    let is_view = |own: &Type| matches!(inside(own), Some(("View", None)));
    match inside(kind) {
        Some(("Binding", Some(value))) => (
            quote! { &impl ::backspin::state::Changeable<#value> },
            quote! { ::backspin::component::Binding::to(#name) },
        ),
        Some(("Vec", Some(value))) if is_view(&value) => (
            quote! { impl ::backspin::view::Children },
            quote! { ::backspin::view::Children::into_views(#name) },
        ),
        Some(("Vec", Some(value))) if matches!(inside(&value), Some(("String", None))) => (
            quote! { impl ::core::iter::IntoIterator<Item = impl ::core::convert::Into<#value>> },
            quote! {
                ::core::iter::IntoIterator::into_iter(#name)
                    .map(::core::convert::Into::into)
                    .collect()
            },
        ),
        Some(("View", None)) => (
            quote! { impl ::backspin::view::IntoView },
            quote! { ::backspin::view::IntoView::into_view(#name) },
        ),
        Some(("String", None)) => (
            quote! { impl ::core::convert::Into<#kind> },
            quote! { ::core::convert::Into::into(#name) },
        ),
        _ => (quote! { #kind }, quote! { #name }),
    }
}

/// What is asked for where a field of this type can be left out, and how it becomes an `Option`.
fn given_or_not(kind: &Type, name: &Ident) -> (TokenStream, TokenStream) {
    let (asked, value) = given(kind, name);
    match inside(kind) {
        Some(("View", None)) => (asked, quote! { ::backspin::component::some_view(#name) }),
        Some(("Vec", Some(_))) => (asked, quote! { ::core::option::Option::Some(#value) }),
        _ => (
            quote! { impl ::backspin::component::Optional<#kind> },
            quote! { ::backspin::component::Optional::optional(#name) },
        ),
    }
}

/// `new(..)` with the inputs, in the order of the fields.
fn new(name: &Ident, visibility: &Visibility, parts: &[Part]) -> TokenStream {
    let inputs = || parts.iter().filter(|part| matches!(part.role, Role::Input));
    let asked = inputs().map(|Part { name, kind, .. }| {
        let (asked, _) = given(kind, name);
        quote! { #name: #asked }
    });
    let taken = inputs().map(|Part { name, kind, .. }| {
        let (_, value) = given(kind, name);
        quote! { let #name: #kind = #value; }
    });
    // Before the inputs go into the struct: a default can look at them.
    let others = parts.iter().filter(|part| !matches!(part.role, Role::Input));
    let begun = others.map(|part| {
        let (Part { name, kind, .. }, start) = (part, start(part, parts, &quote! {}));
        quote! { let #name: #kind = #start; }
    });
    let names = parts.iter().map(|part| &part.name);
    let remembers = parts.iter().any(Part::is_remembered);
    let remembers = remembers.then(|| quote! { .of_one_that_remembers::<Self>() });
    let doc = format!("A `{name}`, to stand in a view.");
    quote! {
        #[doc = #doc]
        #[must_use]
        #[track_caller]
        #visibility fn new(#(#asked),*) -> Self {
            let place_in_view = ::backspin::component::Place::here() #remembers;
            #(#taken)*
            #(#begun)*
            Self { #(#names,)* place_in_view }
        }
    }
}

/// What a field begins with. The default can name fields before it, of which it gets copies: from
/// `this`, `self.`, or from the variables of their names.
fn start(part: &Part, parts: &[Part], this: &TokenStream) -> TokenStream {
    let value = match &part.default {
        Start::Unsaid | Start::Default => quote! { ::core::default::Default::default() },
        Start::Is(value) => {
            let named = named(value, part, parts).into_iter();
            let is_text = matches!(inside(&part.kind), Some(("String", None)));
            let value = if is_text {
                quote! { ::core::convert::Into::into(#value) }
            } else {
                quote! { #value }
            };
            let copies = named.map(|name| {
                quote! { let #name = ::core::clone::Clone::clone(&#this #name); }
            });
            quote! { { #(#copies)* #value } }
        }
    };
    match part.role {
        Role::State => quote! { ::backspin::State::new(#value) },
        _ => value,
    }
}

/// The fields that `value`, the default of `part`, names: an input, or one that stands before it.
fn named<'a>(value: &Expr, part: &Part, parts: &'a [Part]) -> Vec<&'a Ident> {
    let mut found = Names::default();
    found.visit_expr(value);
    let at = parts.iter().position(|own| own.name == part.name).unwrap_or_default();
    let is_there = |(own, input): &(usize, &Part)| *own < at || matches!(input.role, Role::Input);
    let there = parts.iter().enumerate().filter(is_there).map(|(_, own)| &own.name);
    there.filter(|name| found.0.iter().any(|own| *name == own)).collect()
}

/// The variables an expression names. `body` is none in `note.body`, and nor is `clone` in
/// `note.clone()`.
#[derive(Default)]
struct Names(Vec<String>);

impl<'ast> Visit<'ast> for Names {
    fn visit_expr_path(&mut self, own: &'ast ExprPath) {
        self.0.extend(own.path.get_ident().map(Ident::to_string));
    }

    /// Only the macro knows what its words are, so each may be one: `format!("{title}, {}", note.id)`.
    fn visit_macro(&mut self, own: &'ast Macro) {
        self.words(own.tokens.clone());
    }
}

impl Names {
    fn words(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Ident(name) => self.0.push(name.to_string()),
                TokenTree::Group(group) => self.words(group.stream()),
                TokenTree::Literal(text) => {
                    let is_apart = |letter: char| !letter.is_alphanumeric() && letter != '_';
                    self.0.extend(text.to_string().split(is_apart).map(str::to_owned));
                }
                TokenTree::Punct(_) => {}
            }
        }
    }
}

/// The states and memos of `self` begin once more.
fn begun(parts: &[Part]) -> Vec<TokenStream> {
    parts.iter().filter(|part| part.is_remembered()).map(|part| begin(part, parts)).collect()
}

/// The field of `self` is what it begins with.
fn begin(part: &Part, parts: &[Part]) -> TokenStream {
    let (name, start) = (&part.name, start(part, parts, &quote! { self. }));
    quote! { self.#name = #start; }
}

/// Another one with the same inputs. Each has to be `Clone`, which the compiler says by its name.
fn another(parts: &[Part]) -> TokenStream {
    let copied = parts.iter().filter(|part| !part.is_remembered()).map(|Part { name, kind, .. }| {
        let message = format!(
            "`{name}` is an input of a component, so it must be `Clone`: the same row can stand in \
             two views"
        );
        let copy = quote_spanned! { kind.span() => copy(&self.#name) };
        quote! {
            let #name: #kind = {
                #[diagnostic::on_unimplemented(
                    message = #message,
                    label = "`{Self}` is not `Clone`",
                    note = "write `#[derive(Clone)]` over the type, or take an `Rc` of it"
                )]
                trait Input {
                    fn copied(&self) -> Self;
                }
                #[diagnostic::do_not_recommend]
                impl<T: ::core::clone::Clone> Input for T {
                    fn copied(&self) -> Self {
                        ::core::clone::Clone::clone(self)
                    }
                }
                fn copy<T: Input>(input: &T) -> T {
                    input.copied()
                }
                #copy
            };
        }
    });
    let states = parts.iter().filter(|part| part.is_remembered()).map(|Part { name, .. }| {
        quote! { let #name = ::core::clone::Clone::clone(&self.#name); }
    });
    let names = parts.iter().map(|part| &part.name);
    quote! {
        fn another(&self) -> Self {
            let place_in_view = ::core::clone::Clone::clone(&self.place_in_view);
            #(#copied)*
            #(#states)*
            Self { #(#names,)* place_in_view }
        }
    }
}

/// A method for each field that can be left out.
fn methods(visibility: &Visibility, parts: &[Part]) -> Vec<TokenStream> {
    let method = |Part { name, kind, role, docs, .. }: &Part| {
        let is_option = matches!(inside(kind), Some(("Option", Some(_))));
        let (asked, value) = match role {
            Role::Output(value) => {
                let is_plain = matches!(value, Type::Tuple(own) if own.elems.is_empty());
                let hears = if is_plain {
                    quote! { Action }
                } else {
                    quote! { Hears }
                };
                return Some(quote! {
                    #(#docs)*
                    #[must_use]
                    #visibility fn #name<Listener: 'static, Way>(
                        mut self,
                        listener: impl ::backspin::action::#hears<Listener, #value, Way>,
                    ) -> Self {
                        self.#name = ::backspin::component::Output::heard_by(listener);
                        self
                    }
                });
            }
            Role::Optional(own) if is_option => given_or_not(own, name),
            Role::Optional(own) => given(own, name),
            Role::State | Role::Memo | Role::Input => return None,
        };
        let begun = again(name, parts);
        Some(quote! {
            #(#docs)*
            #[must_use]
            #visibility fn #name(mut self, #name: #asked) -> Self {
                self.#name = #value;
                #(#begun)*
                self
            }
        })
    };
    parts.iter().filter_map(method).collect()
}

/// The states that begin with the field `input`, once that has another value.
fn again(input: &Ident, parts: &[Part]) -> Vec<TokenStream> {
    let begins_with_it = |part: &&Part| match (&part.role, &part.default) {
        (Role::State, Start::Is(value)) => named(value, part, parts).contains(&input),
        _ => false,
    };
    parts.iter().filter(begins_with_it).map(|part| begin(part, parts)).collect()
}
