//! Streamable-HTTP MCP server built on `rmcp` + `axum`.
//!
//! [`start`] reads `CHIPSMITH_MCP_PORT` / `CHIPSMITH_MCP_TOKEN`, binds
//! `127.0.0.1:<port>`, and runs the server on a dedicated std thread that owns
//! its own tokio runtime, so the caller (the UI thread) never blocks.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::Arc;

use axum::{
    body::Body,
    extract::State,
    http::{header, Request, Response, StatusCode},
    middleware::{self, Next},
    response::IntoResponse,
    Router,
};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
};

use crate::tools::ChipsmithServer;
use crate::{Bridge, ServerInfo};

/// Default TCP port (`CHIPSMITH_MCP_PORT` overrides it).
pub const DEFAULT_PORT: u16 = 7878;
/// HTTP path the MCP endpoint lives at.
pub const MCP_PATH: &str = "/mcp";

/// Start the server using the environment for configuration:
/// `CHIPSMITH_MCP_PORT` (default 7878) and `CHIPSMITH_MCP_TOKEN` (optional
/// bearer token; when unset the server is open to localhost).
pub fn start(bridge: Bridge) -> anyhow::Result<ServerInfo> {
    let port = match std::env::var("CHIPSMITH_MCP_PORT") {
        Ok(s) => s
            .trim()
            .parse::<u16>()
            .map_err(|e| anyhow::anyhow!("CHIPSMITH_MCP_PORT={s:?} is not a port number: {e}"))?,
        Err(_) => DEFAULT_PORT,
    };
    let token = std::env::var("CHIPSMITH_MCP_TOKEN")
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    start_with(bridge, port, token)
}

/// Start the server on `127.0.0.1:port` (0 = pick a free port; the returned
/// URL carries the real one). `token`, when given, is required as
/// `Authorization: Bearer <token>` on every request.
pub fn start_with(bridge: Bridge, port: u16, token: Option<String>) -> anyhow::Result<ServerInfo> {
    // Bind synchronously so bind errors surface to the caller and port 0 is resolved.
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .map_err(|e| anyhow::anyhow!("cannot bind MCP server on 127.0.0.1:{port}: {e}"))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let url = format!("http://{addr}{MCP_PATH}");

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .thread_name("chipsmith-mcp-blocking")
        .build()?;

    std::thread::Builder::new()
        .name("chipsmith-mcp".into())
        .spawn(move || {
            runtime.block_on(async move {
                let listener = match tokio::net::TcpListener::from_std(listener) {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("chipsmith-mcp: listener error: {e}");
                        return;
                    }
                };
                let router = build_router(bridge, token);
                if let Err(e) = axum::serve(listener, router).await {
                    eprintln!("chipsmith-mcp: server stopped: {e}");
                }
            });
        })?;

    Ok(ServerInfo { url })
}

/// The axum router: `/mcp` served by rmcp's streamable-HTTP tower service,
/// wrapped in the bearer-token check when a token is configured.
fn build_router(bridge: Bridge, token: Option<String>) -> Router {
    let service: StreamableHttpService<ChipsmithServer, LocalSessionManager> =
        StreamableHttpService::new(
            move || Ok(ChipsmithServer::new(bridge.clone())),
            Default::default(),
            StreamableHttpServerConfig::default(),
        );
    let router = Router::new().nest_service(MCP_PATH, service);
    match token {
        Some(t) => router.layer(middleware::from_fn_with_state(
            Arc::new(ExpectedToken(t.into_bytes())),
            require_bearer,
        )),
        None => router,
    }
}

#[derive(Clone)]
struct ExpectedToken(Vec<u8>);

async fn require_bearer(
    State(expected): State<Arc<ExpectedToken>>,
    req: Request<Body>,
    next: Next,
) -> Response<Body> {
    let ok = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "))
        .map(|given| constant_time_eq(given.trim_ascii(), &expected.0))
        .unwrap_or(false);
    if ok {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer realm=\"chipsmith\"")],
            "unauthorized: set Authorization: Bearer <CHIPSMITH_MCP_TOKEN>",
        )
            .into_response()
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
