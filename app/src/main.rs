//! Desktop entry point. Everything lives in the `retromusiclab` library so the
//! Android port (../chipsmith-android) can link the same code as `SDL_main`.

fn main() -> anyhow::Result<()> {
    retromusiclab::run()
}
