//! Integration tests for `InputBackend` (`FallbackInputBackend` and Windows `OsInputBackend`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use whorl_cdp::{FallbackInputBackend, InputBackend, InputBackendError, InputResult, Point, Rect};

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = InputResult<T>> + Send + 'a>>;

struct TargetMismatchPrimary {
    calls: Arc<AtomicUsize>,
}

impl InputBackend for TargetMismatchPrimary {
    fn backend_name(&self) -> &'static str {
        "os"
    }

    fn move_to<'a>(&'a self, _target: Point) -> BoxFuture<'a, Point> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(InputBackendError::TargetMismatch("not foreground".into()))
        })
    }

    fn hover_rect<'a>(&'a self, _rect: Rect) -> BoxFuture<'a, Point> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(InputBackendError::TargetMismatch("not foreground".into()))
        })
    }

    fn click_rect<'a>(&'a self, _rect: Rect) -> BoxFuture<'a, Point> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(InputBackendError::TargetMismatch("not foreground".into()))
        })
    }

    fn type_text<'a>(&'a self, _text: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(InputBackendError::TargetMismatch("not foreground".into()))
        })
    }

    fn press_key<'a>(&'a self, _key: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(InputBackendError::TargetMismatch("not foreground".into()))
        })
    }

    fn scroll<'a>(&'a self, _delta_x: f64, _delta_y: f64, _at: Option<Point>) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(InputBackendError::TargetMismatch("not foreground".into()))
        })
    }
}

struct RecordingCdpFallback {
    calls: Arc<AtomicUsize>,
}

impl InputBackend for RecordingCdpFallback {
    fn backend_name(&self) -> &'static str {
        "cdp"
    }

    fn move_to<'a>(&'a self, target: Point) -> BoxFuture<'a, Point> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(target)
        })
    }

    fn hover_rect<'a>(&'a self, rect: Rect) -> BoxFuture<'a, Point> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Point {
                x: rect.left,
                y: rect.top,
            })
        })
    }

    fn click_rect<'a>(&'a self, rect: Rect) -> BoxFuture<'a, Point> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Point {
                x: rect.left,
                y: rect.top,
            })
        })
    }

    fn type_text<'a>(&'a self, _text: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    fn press_key<'a>(&'a self, _key: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    fn scroll<'a>(&'a self, _delta_x: f64, _delta_y: f64, _at: Option<Point>) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}

#[tokio::test]
async fn auto_fallback_recovers_from_target_mismatch_across_all_input_methods() {
    let primary_calls = Arc::new(AtomicUsize::new(0));
    let fallback_calls = Arc::new(AtomicUsize::new(0));
    let backend = FallbackInputBackend {
        primary: Arc::new(TargetMismatchPrimary {
            calls: Arc::clone(&primary_calls),
        }),
        fallback: Arc::new(RecordingCdpFallback {
            calls: Arc::clone(&fallback_calls),
        }),
    };
    let pt = Point { x: 42.0, y: 84.0 };
    let rect = Rect {
        left: 42.0,
        top: 84.0,
        width: 100.0,
        height: 32.0,
    };

    assert_eq!(backend.backend_name(), "auto");
    assert_eq!(backend.move_to(pt).await.unwrap(), pt);
    assert_eq!(backend.hover_rect(rect).await.unwrap(), pt);
    assert_eq!(backend.click_rect(rect).await.unwrap(), pt);
    backend.type_text("secret").await.unwrap();
    backend.press_key("Enter").await.unwrap();
    backend.scroll(0.0, -240.0, Some(pt)).await.unwrap();

    assert_eq!(primary_calls.load(Ordering::SeqCst), 6);
    assert_eq!(fallback_calls.load(Ordering::SeqCst), 6);
}

#[cfg(windows)]
#[tokio::test]
async fn os_input_backend_fails_closed_with_target_mismatch_when_non_browser_holds_focus() {
    use whorl_cdp::{OsInputBackend, ViewportOrigin, ViewportOriginProvider};

    // PID u32::MAX never owns the foreground window or any visible render viewport.
    let origin_provider: ViewportOriginProvider = Arc::new(|| {
        Box::pin(async {
            Ok(ViewportOrigin {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
            })
        })
    });
    let os_backend = OsInputBackend::new(u32::MAX, origin_provider);
    let pt = Point { x: 50.0, y: 50.0 };
    let rect = Rect {
        left: 20.0,
        top: 20.0,
        width: 60.0,
        height: 30.0,
    };

    assert!(matches!(
        os_backend.press_key("Enter").await,
        Err(InputBackendError::TargetMismatch(_))
    ));
    assert!(matches!(
        os_backend.type_text("hello").await,
        Err(InputBackendError::TargetMismatch(_))
    ));
    assert!(matches!(
        os_backend.move_to(pt).await,
        Err(InputBackendError::TargetMismatch(_))
    ));
    assert!(matches!(
        os_backend.hover_rect(rect).await,
        Err(InputBackendError::TargetMismatch(_))
    ));
    assert!(matches!(
        os_backend.click_rect(rect).await,
        Err(InputBackendError::TargetMismatch(_))
    ));
    assert!(matches!(
        os_backend.scroll(0.0, 120.0, Some(pt)).await,
        Err(InputBackendError::TargetMismatch(_))
    ));
    assert!(matches!(
        os_backend.scroll(0.0, 120.0, None).await,
        Err(InputBackendError::TargetMismatch(_))
    ));
}
