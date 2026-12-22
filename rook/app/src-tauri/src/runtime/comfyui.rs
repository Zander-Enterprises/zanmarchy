//! ComfyUI, the image runner Rook starts as a child: its version, and freeing
//! its models so a chat model has the GPU.

use std::time::{Duration, Instant};

use serde_json::json;

use super::RuntimeError;
use super::http;
use super::locality::Loopback;

pub const PORT: u16 = 8188;
const LIMIT: Duration = Duration::from_secs(10);
/// How long ComfyUI gets to release its GPU memory: it may put the cleanup
/// off for ten seconds.
pub const RELEASE_LIMIT: Duration = Duration::from_secs(30);
/// PyTorch may keep small blocks after every model is unloaded; more than
/// this counts as a model. An estimate, not measured on a real ComfyUI.
const RELEASED: u64 = 256 << 20;

/// ComfyUI's version, which also shows that it answers at `addr`.
pub fn version(addr: Loopback) -> Result<String, RuntimeError> {
    let stats = http::json(addr, "GET", "/system_stats", None, LIMIT)?;
    Ok(stats["system"]["comfyui_version"]
        .as_str()
        .unwrap_or_default()
        .to_string())
}

/// Unloads ComfyUI's models and waits up to `release_limit` until its GPU
/// memory is released. Refuses while it has a job. `POST /free` alone only
/// asks: ComfyUI answers it before it unloads anything.
pub fn free(addr: Loopback, release_limit: Duration) -> Result<(), RuntimeError> {
    if has_jobs(addr)? {
        return Err(RuntimeError::Busy("ComfyUI has an image job".into()));
    }
    let body = json!({ "unload_models": true, "free_memory": true });
    http::json(addr, "POST", "/free", Some(&body), LIMIT)?;
    let asked = Instant::now();
    while reserved(addr)? > RELEASED {
        if asked.elapsed() > release_limit {
            return Err(RuntimeError::StillLoaded(vec!["ComfyUI's models".into()]));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Whether a job runs or waits in ComfyUI's queue.
fn has_jobs(addr: Loopback) -> Result<bool, RuntimeError> {
    let queue = http::json(addr, "GET", "/queue", None, LIMIT)?;
    let (Some(running), Some(pending)) = (
        queue["queue_running"].as_array(),
        queue["queue_pending"].as_array(),
    ) else {
        return Err(RuntimeError::Protocol("/queue listed no jobs".into()));
    };
    Ok(!running.is_empty() || !pending.is_empty())
}

/// The most GPU memory ComfyUI holds on one device, in bytes. The CPU is left
/// out: for it ComfyUI reports the machine's whole RAM.
fn reserved(addr: Loopback) -> Result<u64, RuntimeError> {
    let stats = http::json(addr, "GET", "/system_stats", None, LIMIT)?;
    let missing = || RuntimeError::Protocol("/system_stats told no GPU memory".into());
    let devices = stats["devices"].as_array().ok_or_else(missing)?;
    let held: Option<Vec<u64>> = devices
        .iter()
        .filter(|device| device["type"] != "cpu")
        .map(|device| device["torch_vram_total"].as_u64())
        .collect();
    Ok(held.ok_or_else(missing)?.into_iter().max().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::super::testing;
    use super::*;

    const SHORT: Duration = Duration::from_millis(300);

    fn idle() -> Value {
        json!({"queue_running": [], "queue_pending": []})
    }

    #[test]
    fn freeing_waits_until_the_memory_is_released() {
        let comfyui = testing::comfyui();
        assert_eq!(free(comfyui.addr, RELEASE_LIMIT), Ok(()));
        let requests = comfyui.requests.lock().unwrap().clone();
        // The stand-in still holds the memory in its first answer.
        assert_eq!(requests[0], "GET /queue");
        assert!(requests[1].starts_with("POST /free "), "{requests:?}");
        assert_eq!(requests[2..], ["GET /system_stats", "GET /system_stats"]);
    }

    #[test]
    fn memory_that_is_never_released_is_an_error() {
        let comfyui = testing::comfyui_with(idle(), true);
        assert!(matches!(
            free(comfyui.addr, SHORT),
            Err(RuntimeError::StillLoaded(_))
        ));
    }

    #[test]
    fn the_cpu_holds_no_gpu_memory() {
        let comfyui = testing::serve(|_, path, _| match path {
            "/queue" => (200, idle()),
            "/system_stats" => (
                200,
                json!({"devices": [{"type": "cpu", "torch_vram_total": 32u64 << 30}]}),
            ),
            _ => (200, Value::Null),
        });
        assert_eq!(free(comfyui.addr, SHORT), Ok(()));
    }

    #[test]
    fn an_answer_without_jobs_or_memory_is_an_error() {
        for (queue, stats) in [
            (json!({}), json!({"devices": []})),
            (idle(), json!({})),
            (idle(), json!({"devices": [{"type": "cuda"}]})),
        ] {
            let answers = (queue.clone(), stats.clone());
            let comfyui = testing::serve(move |_, path, _| match path {
                "/queue" => (200, answers.0.clone()),
                "/system_stats" => (200, answers.1.clone()),
                _ => (200, Value::Null),
            });
            assert!(
                matches!(free(comfyui.addr, SHORT), Err(RuntimeError::Protocol(_))),
                "{queue} {stats}"
            );
        }
    }
}
