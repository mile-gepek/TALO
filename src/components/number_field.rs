use std::{
    fmt::{Debug, Display},
    marker::PhantomData,
    str::FromStr,
};

use gpui_component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext, Context, Entity, Subscription, Window};

pub struct InputField<T> {
    input_state: Entity<InputState>,
    _subscription: Subscription,
    _phantom: PhantomData<T>,
}

impl<T: Display + FromStr + 'static + Debug> InputField<T> {
    pub fn new<V: 'static>(
        initial_value: T,
        validator: impl Fn(T) -> bool + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
        on_change: impl Fn(&mut V, &T, Entity<InputState>, &mut Context<V>) + 'static,
    ) -> Self
    where
        <T as FromStr>::Err: Debug,
    {
        let validator =
            move |val: &str, _: &mut App| T::from_str(val).is_ok_and(|num| validator(num));

        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0")
                .validate(validator)
                .step(1.)
                .default_value(initial_value.to_string())
        });
        let subscription = cx.subscribe(&state, move |this, state, event, cx| {
            let field_value = state.read(cx).value();
            if field_value.is_empty() {
                return;
            }
            let value_parsed = match state.read(cx).value().parse() {
                Ok(parsed) => parsed,
                err => {
                    tracing::warn!(
                        "InputField input could not be converted to required type: {err:?}"
                    );
                    return;
                }
            };
            match event {
                InputEvent::Change | InputEvent::PressEnter { .. } => {
                    on_change(this, &value_parsed, state, cx);
                }
                _ => {}
            }
        });
        Self {
            input_state: state,
            _subscription: subscription,
            _phantom: PhantomData,
        }
    }

    pub fn state(&self) -> &Entity<InputState> {
        &self.input_state
    }
}
