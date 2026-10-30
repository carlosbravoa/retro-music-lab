//! Desktop entry point. Everything lives in the `chipsmith` library so the
//! Android port (../chipsmith-android) can link the same code as `SDL_main`.

fn main() -> anyhow::Result<()> {
    chipsmith::run()
}
