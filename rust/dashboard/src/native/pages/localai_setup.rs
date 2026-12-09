//! Local AI page: "Cài Local AI trên Windows" card (Ollama + Gemma 4 E2B provisioning) and the Vietnamese copy of
//! `setupPhases` / `setupErrors` / `aiError` from ui.html. The work itself is `setup::{start,wake,cancel,status}`
//! behind the same dispatcher calls as the WebView page.

use serde_json::Value;

/// `setupPhases[phase]`.
pub fn phase_text(phase: &str) -> Option<&'static str> {
    Some(match phase {
        "idle" => "Chưa chạy cài đặt.",
        "checking" => "Đang kiểm tra Ollama đã cài…",
        "installing" => "Đang cài Ollama chính thức bằng WinGet…",
        "starting_server" => "Đang kiểm tra tiến trình Ollama và khởi động nếu cần…",
        "checking_model" => "Đang kiểm tra Gemma 4 E2B local…",
        "pulling" => "Đang tải Gemma 4 E2B; có thể mất vài phút…",
        "ready" => "Đã xác nhận tag model local và metadata hỗ trợ ảnh; chưa thử ảnh thật.",
        "external_busy" => "Một cửa sổ SIG4A khác đang cài. Đợi cửa sổ đó hoàn tất.",
        "cancelled" => "Đã yêu cầu dừng các tiến trình cài đặt do SIG4A khởi chạy.",
        _ => return None,
    })
}

/// `setupErrors[code]`.
pub fn error_text(code: &str) -> Option<&'static str> {
    Some(match code {
        "busy" => "Một cửa sổ khác đã bắt đầu cài. Đợi rồi thử lại.",
        "winget_unavailable" => "Không tìm được WinGet đã xác minh. Cài hoặc cập nhật App Installer từ Microsoft Store rồi thử lại.",
        "untrusted_ollama" => "Không xác minh được chữ ký hoặc vị trí Ollama. Cài lại Ollama chính thức rồi thử.",
        "ollama_missing" => "Không tìm thấy Ollama chính thức sau khi cài. Kiểm tra Ollama rồi thử lại.",
        "installer_processes_active" => "Chưa chạy WinGet: đang có Ollama, Ollama App hoặc llama-server.exe. Hãy tự thoát các tiến trình đó rồi thử lại. SIG4A không dừng chúng.",
        "installer_host_override" => "Chưa chạy WinGet vì OLLAMA_HOST đang đặt khác địa chỉ mặc định 127.0.0.1:11434. Hãy kiểm tra biến môi trường Windows hoặc cài thủ công; SIG4A không tự đổi biến đó.",
        "installer_host_unverified" => "Không đọc được cấu hình OLLAMA_HOST của Windows, nên SIG4A chưa chạy WinGet. Thử lại hoặc cài Ollama thủ công.",
        "process_scan_failed" => "Không xác minh được các tiến trình đang chạy, nên SIG4A chưa chạy WinGet. Thử lại sau.",
        "port_conflict" => "Cổng 11434 không thuộc một Ollama đã xác minh chỉ nghe loopback. SIG4A không dừng hay đổi cài đặt của tiến trình đó.",
        "server_unavailable" => "Ollama không còn lắng nghe ở 127.0.0.1:11434. Kiểm tra tiến trình rồi thử lại.",
        "server_failed" => "Ollama không khởi động được. Kiểm tra log Ollama và thử lại.",
        "server_timeout" => "Ollama chưa mở cổng sau 30 giây. Kiểm tra log Ollama và thử lại.",
        "install_timeout" => "Cài Ollama quá thời gian chờ. Kiểm tra lại App Installer rồi thử.",
        "install_failed" => "WinGet không cài được. Nếu cần chấp nhận điều khoản, xem và xử lý trực tiếp trong WinGet, rồi thử lại.",
        "model_check_failed" => "Không đọc được danh sách hoặc metadata Gemma từ Ollama. Kiểm tra phiên bản Ollama và thử lại.",
        "model_conflict" => "Đã có tag gemma4:e2b nhưng không xác nhận là model local có vision. SIG4A không tải ghi đè tag này.",
        "pull_failed" => "Không tải được Gemma từ Ollama. Kiểm tra mạng và dung lượng trống, rồi thử lại.",
        "pull_timeout" => "Tải Gemma quá 20 phút. Kiểm tra mạng rồi thử lại.",
        "model_not_found" => "Đã chạy tải nhưng không thấy Gemma local. Kiểm tra Ollama và thử lại.",
        "process_start_failed" => "Windows không khởi chạy được thành phần đã xác minh. Kiểm tra chính sách thiết bị.",
        "untrusted_executable" => "Không xác minh được đường dẫn tuyệt đối. Không có tiến trình nào được chạy.",
        "elevated" => "Hãy mở SIG4A không dùng Run as administrator rồi thử lại.",
        "elevation_unknown" => "Không xác minh được quyền tiến trình. Mở SIG4A dưới tài khoản thường rồi thử lại.",
        "lock_unavailable" => "Không tạo được khóa cài đặt. Mở lại SIG4A rồi thử.",
        "job_unavailable" => "Windows không cho chạy thành phần trong tiến trình được kiểm soát. Cài Ollama thủ công từ nguồn chính thức.",
        "test_disabled" => "Không cài thật trong bài kiểm thử.",
        _ => return None,
    })
}

/// `aiError(code, ai, kind)`.
pub fn ai_error(code: &str, ocr: bool) -> &'static str {
    match code {
        "missing_endpoint" => "Chưa có endpoint. Nhập địa chỉ HTTP loopback trong Cài đặt Local AI.",
        "missing_model" => "Chưa chọn model. Lấy danh sách và chọn một model local.",
        "managed_unsaved" => "Chưa bật Local AI managed trong cấu hình. Bấm Lưu Local AI trước rồi kiểm tra.",
        "invalid_endpoint" => "Endpoint không hợp lệ. Dùng HTTP loopback (127.0.0.1, localhost hoặc [::1]) và port.",
        "invalid_backend" => "Backend không hợp lệ. Chọn Ollama hoặc llama.cpp.",
        "invalid_model" => "Model không hợp lệ. Chọn ID model cục bộ từ danh sách.",
        "model_missing" => "Server không tìm thấy model hoặc API chat. Chọn model trong danh sách và kiểm tra backend.",
        "invalid_prompt" => "Prompt tùy chỉnh không hợp lệ hoặc phần nội dung sau khi chèn quá dài. Kiểm tra placeholder {text}/{target}.",
        "busy" => "Local AI đang xử lý yêu cầu khác. Đợi yêu cầu đó kết thúc rồi thử lại.",
        "timeout" => "Local AI hết thời gian chờ. Thử lại khi model đã tải xong hoặc chọn model nhẹ hơn.",
        "unreachable" => "Không kết nối được Local AI. Khởi động server loopback và kiểm tra port.",
        "not_ready" => "Server đã phản hồi nhưng báo chưa sẵn sàng. Đợi server tải model rồi thử lại.",
        "request_rejected" if ocr => "Server từ chối ảnh OCR. Kiểm tra backend và chọn model hỗ trợ ảnh (vision).",
        "request_rejected" => "Server từ chối yêu cầu. Kiểm tra backend và chọn model phù hợp.",
        "invalid_response" => "Server trả dữ liệu không đúng định dạng. Kiểm tra đúng backend và endpoint.",
        "server_error" => "Server từ chối yêu cầu. Kiểm tra trạng thái server và cấu hình backend.",
        "empty_response" => "Model không trả nội dung. Thử lại hoặc đổi model.",
        "request_too_large" => "Nội dung hoặc ảnh quá lớn. Giảm kích thước rồi thử lại.",
        "invalid_image" => "Ảnh không hợp lệ. Dán hoặc chụp lại ảnh PNG, JPEG hoặc WebP (tối đa 6 MB).",
        "configuration_changed" => "Cấu hình đã đổi khi đang xử lý. Chạy lại với cấu hình mới.",
        _ => "Không gọi được Local AI từ dashboard. Thử lại hoặc mở lại dashboard.",
    }
}

/// What `renderAiSetup` needs to know to draw the card.
pub struct View<'a> {
    pub state: &'a Value,
    /// A start/wake/cancel call is in flight.
    pub busy: bool,
    /// Why "Chọn preset Gemma 4 E2B" is disabled (unsaved edits, a check in progress or a stale setup run).
    pub apply_blocked: bool,
}

impl View<'_> {
    pub fn phase(&self) -> &str {
        self.state["phase"].as_str().unwrap_or("idle")
    }

    pub fn active(&self) -> bool {
        self.state["active"].as_bool() == Some(true)
    }

    pub fn can_cancel(&self) -> bool {
        self.state["can_cancel"].as_bool() == Some(true)
    }

    pub fn wake_only(&self) -> bool {
        self.state["wake_only"].as_bool() == Some(true)
    }

    pub fn ready(&self) -> bool {
        self.phase() == "ready"
    }

    pub fn apply_visible(&self) -> bool {
        self.ready() && !self.wake_only()
    }

    /// The status line under the buttons.
    pub fn label(&self) -> String {
        let s = self.state;
        let (ready, wake_only) = (self.ready(), self.wake_only());
        let started = s["started_server"].as_bool() == Some(true);
        let mut label = if wake_only && ready {
            if started { "Đã khởi động Ollama đã xác minh." } else { "Ollama đã chạy sẵn và đã được xác minh." }.to_owned()
        } else {
            phase_text(self.phase())
                .or_else(|| s["code"].as_str().and_then(error_text))
                .unwrap_or("Không hoàn tất được cài đặt. Mở lại SIG4A hoặc cài Ollama thủ công.")
                .to_owned()
        };
        if ready && !wake_only {
            label.push_str(if started {
                " SIG4A đã khởi động server chỉ trên 127.0.0.1; chế độ cloud tắt ở tiến trình mới."
            } else {
                " SIG4A dùng server Ollama đã xác minh trên cổng 11434, có thể đang chạy sẵn hoặc do trình cài khởi động. Chưa xác nhận cài đặt cloud của server đó."
            });
        }
        if ready && self.apply_blocked && !self.busy {
            label.push_str(" Nếu vừa sửa cấu hình, hãy lưu và chạy kiểm tra cài đặt lại trước khi chọn preset.");
        }
        if let Some(code) = s["exit_code"].as_u64().or_else(|| s["exit_code"].as_i64().map(|n| n as u64)) {
            label.push_str(&format!(" Mã Windows: 0x{code:X}."));
        }
        label
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn labels_follow_ui_html() {
        let idle = json!({"phase":"idle"});
        assert_eq!(View { state: &idle, busy: false, apply_blocked: false }.label(), "Chưa chạy cài đặt.");
        let failed = json!({"phase":"failed","code":"port_conflict","exit_code":5});
        let l = View { state: &failed, busy: false, apply_blocked: false }.label();
        assert!(l.starts_with("Cổng 11434") && l.ends_with("Mã Windows: 0x5."), "{l}");
        let unknown = json!({"phase":"failed","code":"zzz"});
        assert!(View { state: &unknown, busy: false, apply_blocked: false }.label().starts_with("Không hoàn tất"));
        let ready = json!({"phase":"ready","started_server":true});
        let v = View { state: &ready, busy: false, apply_blocked: true };
        assert!(v.apply_visible());
        assert!(v.label().contains("chế độ cloud tắt") && v.label().contains("trước khi chọn preset"));
        let wake = json!({"phase":"ready","wake_only":true});
        let v = View { state: &wake, busy: false, apply_blocked: false };
        assert_eq!(v.label(), "Ollama đã chạy sẵn và đã được xác minh.");
        assert!(!v.apply_visible());
    }
}
