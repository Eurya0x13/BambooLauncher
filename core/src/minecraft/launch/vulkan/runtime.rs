use std::{
    io::BufRead,
    process::Child,
    time::{Duration, Instant},
};

const STARTUP_LOG_LIMIT: u64 = 1024 * 1024;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct RuntimeGraphics {
    backend: Option<String>,
    driver: Option<String>,
    device: Option<String>,
    failures: Vec<String>,
}

impl RuntimeGraphics {
    fn read_line(&mut self, line: &str) {
        // The official Log4j console config uses XML. A custom console config
        // may emit the same message as plain text after the log prefix.
        let message = if let Some((_, message)) = line.split_once("<log4j:Message><![CDATA[") {
            message.strip_suffix("]]></log4j:Message>").unwrap_or("")
        } else if line.starts_with('[') {
            line.split_once("]: ").map_or("", |(_, message)| message)
        } else {
            line
        };
        if let Some((backend, driver)) = message
            .strip_prefix("Using graphics backend ")
            .and_then(|value| value.split_once(", using drivers: "))
        {
            self.backend = Some(backend.to_owned());
            self.driver = Some(driver.to_owned());
        } else if let Some(device) = message.strip_prefix("Using graphics device: ") {
            self.device = Some(device.to_owned());
        } else if let Some(device) = message
            .strip_prefix("OpenGL Renderer: ")
            .or_else(|| message.strip_prefix("OpenGL renderer string: "))
            .or_else(|| message.strip_prefix("OpenGL GPU: "))
            .filter(|name| !name.trim().is_empty())
        {
            self.backend = Some("OpenGL".into());
            self.device = Some(device.to_owned());
        } else if let Some(backend) = message.strip_prefix("Failed to create backend ")
            && !self.failures.iter().any(|name| name == backend)
            && self.failures.len() < 4
        {
            self.failures.push(backend.to_owned());
        }
    }

    fn details(self) -> Vec<String> {
        let mut result = Vec::new();
        if let Some(backend) = self.backend {
            result.push(tr_format!("图形后端 - {}", backend));
        } else {
            result.push(tr!("尚无游戏日志可确认实际图形后端。").into());
        }
        if let Some(driver) = self.driver {
            result.push(tr_format!("驱动版本 - {}", driver));
        }
        if let Some(device) = self.device {
            result.push(tr_format!("显卡 - {}", device));
        } else {
            result.push(tr!("游戏日志未报告实际使用的显卡。").into());
        }
        result.extend(
            self.failures
                .into_iter()
                .map(|backend| tr_format!("Minecraft 初始化 {} 失败，错误栈见游戏日志。", backend)),
        );
        result
    }
}

/// Read only this child's startup output from the offset captured before spawn.
pub(in crate::minecraft::launch) fn observe_runtime(
    child: &mut Child,
    output: Option<impl BufRead>,
    mut poll: impl FnMut(&mut Child) -> std::io::Result<Option<std::process::ExitStatus>>,
) -> Vec<String> {
    let mut graphics = RuntimeGraphics::default();
    let Some(output) = output else {
        return graphics.details();
    };
    let mut output = output.take(STARTUP_LOG_LIMIT);
    let mut line = Vec::new();
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    while Instant::now() < deadline && output.limit() > 0 {
        match output.read_until(b'\n', &mut line) {
            Ok(0) => {
                if !matches!(poll(child), Ok(None)) {
                    // Drain the bytes written between reaching EOF and child exit.
                    while matches!(output.read_until(b'\n', &mut line), Ok(1..)) {
                        graphics.read_line(String::from_utf8_lossy(&line).trim());
                        line.clear();
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(_) if line.ends_with(b"\n") => {
                graphics.read_line(String::from_utf8_lossy(&line).trim());
                if graphics.backend.is_some() && graphics.device.is_some() {
                    break;
                }
                line.clear();
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    graphics.details()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_requires_game_evidence_instead_of_requested_gpu() {
        let mut graphics = RuntimeGraphics::default();
        graphics.read_line("Requested GPU - Example");
        assert_eq!(graphics.device, None);
        graphics.read_line("[Render thread/INFO]: OpenGL Renderer: Mesa Intel UHD");
        assert_eq!(graphics.device.as_deref(), Some("Mesa Intel UHD"));
        assert_eq!(graphics.backend.as_deref(), Some("OpenGL"));
    }

    #[test]
    fn reads_minecraft_backend_device_and_failed_attempt_from_console() {
        let mut graphics = RuntimeGraphics::default();
        graphics.read_line("[07:35:47] [Render thread/ERROR]: Failed to create backend Vulkan");
        graphics.read_line("<log4j:Message><![CDATA[Using graphics backend OpenGL, using drivers: 4.6 Mesa 26.2.7]]></log4j:Message>");
        graphics.read_line("[07:35:47] [Render thread/INFO]: Using graphics device: zink Vulkan 1.4(NVIDIA GeForce GTX 960) (Mesa)");
        graphics.read_line("Using graphics device extensions: VK_KHR_swapchain (D)");
        assert_eq!(graphics.backend.as_deref(), Some("OpenGL"));
        assert_eq!(graphics.driver.as_deref(), Some("4.6 Mesa 26.2.7"));
        assert_eq!(
            graphics.device.as_deref(),
            Some("zink Vulkan 1.4(NVIDIA GeForce GTX 960) (Mesa)")
        );
        assert_eq!(graphics.failures, ["Vulkan"]);
    }
}
