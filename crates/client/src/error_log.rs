//! 配布版でも、警告とエラーを `shared::log`（`client.log`）に残す。

use std::sync::Once;

/// プロセスで最初の 1 回だけ設定する。ローダーロックの中（`DllMain`）からは呼ばない。
pub fn setup() {
    static SETUP: Once = Once::new();
    SETUP.call_once(|| {
        shared::log::init("client");
        // debug ビルドは `trace` が受け持つ
        #[cfg(not(debug_assertions))]
        release::subscribe();
    });
}

#[cfg(not(debug_assertions))]
mod release {
    use tracing::{field::Field, Event, Level, Metadata, Subscriber};
    use tracing_subscriber::{
        field::Visit,
        layer::{Context, SubscriberExt as _},
        util::SubscriberInitExt as _,
        Layer,
    };

    pub fn subscribe() {
        let _ = tracing_subscriber::registry().with(Errors).try_init();
    }

    struct Errors;

    impl<S: Subscriber> Layer<S> for Errors {
        fn enabled(&self, metadata: &Metadata<'_>, _: Context<'_, S>) -> bool {
            *metadata.level() <= Level::WARN && metadata.target().starts_with("kuzukey_windows")
        }

        fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
            let mut message = Message(String::new());
            event.record(&mut message);
            let metadata = event.metadata();
            shared::log::write(
                metadata.level().as_str(),
                &format_args!(
                    "{}:{} {}",
                    metadata.file().unwrap_or_default(),
                    metadata.line().unwrap_or_default(),
                    message.0
                ),
            );
        }
    }

    struct Message(String);

    impl Visit for Message {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                self.0 = format!("{value:?}");
            }
        }
    }
}
