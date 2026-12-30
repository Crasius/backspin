//! `#[component]`: what a struct's fields say of a part of a view, as a `new(..)` with its inputs and
//! a method for everything that can be left out.

use proc_macro2::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{
    Attribute, Expr, Field, Fields, FieldsNamed, GenericArgument, Ident, ItemStruct, Meta,
    PathArguments, Type, Visibility, parse_quote,
};

/// What a field is, by the name of its type.
enum Role {
    /// `State<T>`: it begins with this and stays with the component.
    State,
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
    default: Option<TokenStream>,
    docs: Vec<Attribute>,
}

pub(crate) fn write(mut input: ItemStruct) -> syn::Result<TokenStream> {
    let parts = parts(&mut input)?;
    let (name, visibility) = (&input.ident, &input.vis);
    let (impls, types, wheres) = input.generics.split_for_impl();
    let (new, methods) = (new(name, visibility, &parts), methods(visibility, &parts));
    let states = parts.iter().filter(|part| matches!(part.role, Role::State));
    let states: Vec<_> = states.map(|part| &part.name).collect();
    let remembers = !states.is_empty();
    Ok(quote! {
        #input

        #[allow(dead_code, reason = "nobody has to use all that a component offers")]
        impl #impls #name #types #wheres {
            #new
            #(#methods)*
        }

        impl #impls ::backspin::component::Made for #name #types #wheres {
            const REMEMBERS: bool = #remembers;

            fn place(&self) -> &::backspin::component::Place {
                &self.place_in_view
            }

            fn place_mut(&mut self) -> &mut ::backspin::component::Place {
                &mut self.place_in_view
            }

            fn remember(&mut self, before: &Self) {
                #(self.#states = ::core::clone::Clone::clone(&before.#states);)*
            }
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
    let mut default = None;
    for attribute in field.attrs.extract_if(.., |own| own.path().is_ident("default")) {
        default = Some(match &attribute.meta {
            Meta::Path(_) => quote! { ::core::default::Default::default() },
            Meta::List(own) => {
                let value: Expr = own.parse_args()?;
                quote! { #value }
            }
            Meta::NameValue(own) => {
                return Err(syn::Error::new_spanned(own, "write it as `#[default(..)]`"));
            }
        });
    }
    let kind = field.ty.clone();
    let role = match inside(&kind) {
        Some(("State", _)) => Role::State,
        Some(("Output", _)) if default.is_some() => {
            return Err(syn::Error::new_spanned(field, "an `Output` begins without a listener"));
        }
        Some(("Output", value)) => Role::Output(value.unwrap_or_else(|| parse_quote!(()))),
        Some(("Option", Some(value))) => Role::Optional(value),
        _ if default.is_some() => Role::Optional(kind.clone()),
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
    let known = ["State", "Output", "Option", "Binding", "Vec", "String", "View"];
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
            quote! { &impl ::backspin::state::Bind<#value> },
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
    let begun = parts.iter().filter_map(|Part { name, kind, role, default, .. }| {
        let start = default.clone();
        let start = start.unwrap_or_else(|| quote! { ::core::default::Default::default() });
        let value = match role {
            Role::Input => return None,
            Role::State => quote! { ::backspin::State::new(#start) },
            Role::Optional(own) if matches!(inside(own), Some(("String", None))) => {
                quote! { ::core::convert::Into::into(#start) }
            }
            Role::Output(_) | Role::Optional(_) => start,
        };
        Some(quote! { let #name: #kind = #value; })
    });
    let names = parts.iter().map(|part| &part.name);
    let doc = format!("A `{name}`, to stand in a view.");
    quote! {
        #[doc = #doc]
        #[must_use]
        #[track_caller]
        #visibility fn new(#(#asked),*) -> Self {
            let place_in_view = ::backspin::component::Place::here();
            #(#taken)*
            #(#begun)*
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
                return Some(quote! {
                    #(#docs)*
                    #[must_use]
                    #visibility fn #name<Listener: 'static, Way>(
                        mut self,
                        listener: impl ::backspin::action::Action<Listener, #value, Way>,
                    ) -> Self {
                        self.#name = ::backspin::component::Output::to(listener);
                        self
                    }
                });
            }
            Role::Optional(own) => given(own, name),
            Role::State | Role::Input => return None,
        };
        let value = if is_option {
            quote! { ::core::option::Option::Some(#value) }
        } else {
            value
        };
        Some(quote! {
            #(#docs)*
            #[must_use]
            #visibility fn #name(mut self, #name: #asked) -> Self {
                self.#name = #value;
                self
            }
        })
    };
    parts.iter().filter_map(method).collect()
}
