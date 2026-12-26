//! The async-io runtime, with no tokio anywhere.

use std::{net::SocketAddr, time::Duration};

use backon::{ConstantBuilder, Retryable};
use futures::executor::block_on;
use transit_async_io::RtAsyncIo;
use transit_client::{ClientOptions, RouteError, TransitClient};
use transit_core::{error, route};
use transit_rt::Runtime;
use transit_server::{ServeOptions, cx::TransitCx, router::Router};
use transit_tcp::TransitTcp;

error! {
    Never("never");
    PlainError = Never;
}

route! {
    Double(u32) -> Result<u32, PlainError>;
    Hang() -> Result<(), PlainError>;
}

async fn double(_: TransitCx<()>, n: u32) -> Result<u32, PlainError> {
    Ok(n * 2)
}

async fn hang(_: TransitCx<()>, (): ()) -> Result<(), PlainError> {
    std::future::pending().await
}

#[test]
fn the_async_io_runtime_works_on_its_own() {
    let port = portpicker::pick_unused_port().expect("no free ports");
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let router = Router::<()>::stateless()
        .route::<Double, _>(double)
        .route::<Hang, _>(hang)
        .build();

    RtAsyncIo::spawn(async move {
        transit_server::serve::<RtAsyncIo, TransitTcp, _>(addr, ServeOptions::default(), router)
            .await
            .unwrap();
    });

    block_on(async {
        let connect = || {
            TransitClient::<RtAsyncIo, TransitTcp>::connect(
                addr.to_string(),
                ClientOptions {
                    timeout: Duration::from_millis(200),
                    ..ClientOptions::default()
                },
            )
        };
        let client = connect
            .retry(
                ConstantBuilder::default()
                    .with_delay(Duration::from_millis(20))
                    .with_max_times(100),
            )
            .sleep(RtAsyncIo::sleep)
            .await
            .unwrap();

        assert_eq!(client.route::<Double>(21).await.unwrap().unwrap(), 42);

        // Its timers work too.
        let reply = client.route::<Hang>(()).await;
        assert!(
            matches!(reply, Err(RouteError::Timeout { .. })),
            "{reply:?}"
        );
    });
}
