//! Vietnamese copy of the Live Translate page, taken verbatim from ui.html (`liveLabels`, `liveErrors`,
//! `liveModelMessages`, `liveModelErrors`, `checkLabels` and the static markup).

pub const KICKER: &str = "Phụ đề trực tiếp";
pub const TITLE: &str = "Live Translate";
pub const SRC_PLAYBACK: &str = "Tiếng máy";
pub const SRC_MIC: &str = "Micro";
pub const START: &str = "Bắt đầu";
pub const RESUME: &str = "Tiếp tục";
pub const PAUSE: &str = "Tạm dừng";
pub const STOP: &str = "Dừng";
pub const STATUS_INITIAL: &str = "Cần cài helper và model local trước khi dùng.";
pub const STATUS_OFFLINE: &str = "Không kết nối được với dashboard Windows.";
pub const STATUS_LISTING: &str = "Đang đọc danh sách thiết bị…";
pub const STATUS_IDLE: &str = "Bấm Bắt đầu để nghe nguồn đã chọn.";
pub const STATUS_PAUSED: &str = "Bấm Tiếp tục để nghe lại, hoặc Dừng trước khi thử âm thanh.";
pub const STATUS_UNKNOWN_CODE: &str = "Phiên đã dừng. Kiểm tra helper rồi thử lại.";
pub const EN_PLACEHOLDER: &str = "Waiting for English speech…";
pub const PRIVACY: &str = "Chỉ nghe sau khi bấm Bắt đầu hoặc Tiếp tục. Giữ tối đa 120 đoạn gần nhất trong phiên, không lưu vào máy.";
pub const SETTINGS: &str = "Tuỳ chọn âm thanh và model";
pub const FIELD_SOURCE: &str = "Nguồn âm thanh";
pub const FIELD_DEVICE: &str = "Thiết bị";
pub const FIELD_GAIN: &str = "Tăng âm cho nguồn này";
pub const DEVICE_DEFAULT_PLAYBACK: &str = "Thiết bị phát mặc định";
pub const DEVICE_PICK_MIC: &str = "Chọn micro…";
pub const DEVICE_DEFAULT_SUFFIX: &str = " (mặc định)";
pub const HINT_PLAYBACK: &str = "Tiếng máy nghe mọi ứng dụng phát âm thanh qua thiết bị đã chọn, gồm cả thông báo.";
pub const HINT_MIC: &str = "Chọn đúng micro cần dùng. Ứng dụng không tự chuyển nguồn.";
pub const HINT_GAIN: &str = "Chỉ tăng âm trong Sig4a, không đổi âm lượng Windows. Bắt đầu ở 0 dB, thử từng mức; giảm nếu nghe rè hoặc nhiều nhiễu.";
pub const TRANSLATE: &str = "Bản dịch tiếng Việt thử nghiệm";
pub const ENGLISH_ONLY: &str = "Chỉ phụ đề English";
pub const PIN: &str = "Ghim cửa sổ trên cùng";
pub const VI_WARNING: &str = "Gemma 4 E2B chạy cục bộ và đọc tối đa hai cụm tiếng Anh trước đó. Nếu cụm kết thúc giữa câu, bản dịch có thể đợi thêm tối đa 1 giây để lấy ngữ cảnh. Hãy đối chiếu tên, số và ý quan trọng với tiếng Anh.";
pub const MODEL_HEADING: &str = "Model tiếng Anh chạy offline";
pub const MODEL_INFO: &str = "Cài model nhận dạng giọng nói Sherpa-ONNX từ GitHub chính thức. Tải khoảng 310 MB, giữ lại khoảng 72,5 MB trong thư mục app và cần ít nhất 450 MB trống. Không gửi âm thanh hay phụ đề; cài xong cũng không tự bật microphone. Có thể kiểm tra model đã có mà không tải gì.";
pub const MODEL_VERIFY: &str = "Kiểm tra model đã cài";
pub const MODEL_INSTALL: &str = "Cài model tiếng Anh";
pub const MODEL_CANCEL: &str = "Hủy";
pub const MODEL_ASKING_INSTALL: &str = "Đang mở xác nhận của Windows…";
pub const MODEL_ASKING_VERIFY: &str = "Đang yêu cầu xác minh model ngoại tuyến…";
pub const MODEL_CANCEL_FAILED: &str = "Không gửi được yêu cầu hủy. Đóng app để dừng tiến trình.";
pub const REFRESH: &str = "Làm mới thiết bị";
pub const CHECK_START: &str = "Thử âm thanh (5 giây)";
pub const CHECK_STOP: &str = "Dừng thử";
pub const CHECK_PAUSED_TIP: &str = "Dừng phiên đang tạm dừng trước khi thử âm thanh.";
pub const CHECK_NO_MODEL: &str = "Model nhận dạng tiếng Anh chưa sẵn sàng; lần thử vẫn đo mức âm thanh.";
pub const CHECK_STARTING: &str = "Đang mở thiết bị đã chọn…";
pub const CHECK_LISTENING: &str = "● Đang thử nguồn âm thanh (tối đa 5 giây)…";
pub const CHECK_STOPPED: &str = "Lần thử đã dừng.";
pub const VI_CHECKING: &str = "Không dịch trong lần thử âm thanh.";
pub const VI_WAITING: &str = "Đang chờ bản dịch…";
pub const VI_OFF: &str = "Đang tắt dịch tiếng Việt.";
pub const VI_PENDING: &str = "Đang chờ dịch";
pub const VI_SKIPPED: &str = "Đã bỏ qua";
pub const VI_UNAVAILABLE: &str = "Không dịch được";

pub fn lamp(phase: &str) -> Option<&'static str> {
    Some(match phase {
        "idle" => "Chưa nghe",
        "starting" => "Đang mở thiết bị…",
        "listening" => "● Đang nghe",
        "stopping" => "Đang nhả thiết bị…",
        "paused" => "Tạm dừng · Không nghe",
        _ => return None,
    })
}

pub const LAMP_CHECKING: &str = "● Đang nghe thử";

pub fn error(code: &str) -> &'static str {
    match code {
        "backend_missing" => "Chưa cài helper Live Translate. Cài gói helper vào thư mục live-translate cạnh dashboard, rồi thử lại.",
        "model_missing" => "Thiếu model nhận dạng local. Cài model Live Translate rồi thử lại.",
        "device_missing" => "Thiết bị không khả dụng. Làm mới danh sách và chọn đúng nguồn.",
        "device_lost" => "Mất thiết bị. Phiên đã dừng; hãy chọn lại nguồn và tự bấm Bắt đầu.",
        "permission_denied" => "Windows chưa cấp quyền micro cho ứng dụng desktop.",
        "translation_unavailable" => "Không có bản dịch thử nghiệm. Phụ đề tiếng Anh vẫn hoạt động.",
        "consent_required" => "Cần xác nhận cảnh báo trước khi bật dịch thử nghiệm.",
        "busy" => "Phiên đang bận. Dừng trước khi thử lại.",
        "view_lost" => "Không còn thấy cửa sổ phụ đề. Phiên đã dừng. Bấm Bắt đầu khi muốn nghe lại.",
        "timeout" => "Helper không phản hồi kịp và đã bị dừng. Thử lại sau khi kiểm tra thiết bị hoặc model.",
        "protocol_error" => "Helper không tương thích hoặc đã ngắt. Phiên đã dừng.",
        "internal" => "Không thể khởi động hoặc giám sát helper. Cài lại gói helper.",
        _ => STATUS_UNKNOWN_CODE,
    }
}

pub fn skip_label(reason: &str) -> &'static str {
    match reason {
        "evicted" => "Hàng đợi đầy",
        "empty" => "Không có bản dịch",
        _ => "Đã bỏ qua: bản dịch quá dài",
    }
}

pub fn check_label(outcome: &str) -> &'static str {
    match outcome {
        "silent" => "Không thấy tín hiệu đủ rõ cho nhận giọng. Kiểm tra nguồn, phát tiếng hoặc nói vào micro rồi thử lại.",
        "weak_sample" => "Đã nhận được mẫu tiếng Anh sau khi xử lý, nhưng tín hiệu đầu vào yếu.",
        "audible_no_sample" => "Có tín hiệu âm thanh, nhưng chưa nhận được mẫu tiếng Anh.",
        "model_unavailable" => "Có tín hiệu âm thanh, nhưng không mở được model tiếng Anh.",
        "model_not_ready" => "Có tín hiệu âm thanh, nhưng model tiếng Anh chưa khởi động xong trong thời gian thử.",
        "sample" => "Có tín hiệu và nhận được mẫu tiếng Anh.",
        "unavailable" => "Không mở được nguồn đã chọn. Kiểm tra thiết bị và quyền, rồi thử lại.",
        "backend_missing" => "Thiếu bộ chạy Live Translate. Giải nén gói ZIP đầy đủ của Sig4a rồi thử lại.",
        "failed" => "Lần thử dừng vì helper không phản hồi hoặc gặp lỗi.",
        _ => CHECK_STOPPED,
    }
}

pub fn model_message(state: &str) -> &'static str {
    match state {
        "awaiting_heartbeat" => "Đã xác nhận. Đang kiểm tra cửa sổ rồi mới bắt đầu…",
        "starting" => "Đang khởi chạy bộ cài…",
        "downloading" => "Đang tải model tiếng Anh…",
        "checking_archive" => "Đang xác minh gói tải…",
        "extracting" => "Đang giải nén model…",
        "checking_files" => "Đang xác minh các tệp model…",
        "committing" => "Đang lưu model vào thư mục ứng dụng…",
        "ready" => "Model tiếng Anh đã được xác minh và sẵn sàng. Bấm Bắt đầu khi bạn muốn nghe.",
        "cancelled" => "Đã hủy cài đặt.",
        "declined" => "Bạn đã từ chối. Không có tệp hay dữ liệu mạng nào được tạo.",
        "failed" => "Không hoàn tất. Hãy xem nguyên nhân và thử lại.",
        _ => "Chưa xác minh model. Chọn Kiểm tra để xác minh ngoại tuyến hoặc Cài model khi cần.",
    }
}

/// Shown before anything was requested on this page (the static markup default).
pub const MODEL_INITIAL: &str = "Chưa xác minh model. Chọn kiểm tra hoặc cài khi cần.";

pub fn model_error(code: &str) -> &'static str {
    match code {
        "stale_confirmation" => "Xác nhận đã hết hạn. Hãy mở lại Live Translate và bấm Cài model lần nữa.",
        "backend_missing" => "Thiếu helper Live Translate. Cài gói ZIP đầy đủ của Sig4a rồi thử lại.",
        "busy" => "Live Translate đang bận. Dừng phiên hoặc lần thử âm thanh trước.",
        "not_installed" => "Chưa có model tiếng Anh trong thư mục ứng dụng.",
        "needs_repair" => "Model hiện có không hợp lệ; ứng dụng không tự ghi đè. Sao lưu thư mục live-translate/models hoặc giải nén bộ Sig4a vào một thư mục mới để cài lại.",
        "access_denied" => "Không có quyền ghi vào thư mục model. Giải nén ứng dụng vào thư mục bạn có quyền ghi.",
        "insufficient_space" => "Không đủ dung lượng trống. Cần ít nhất 450 MB.",
        "network_unavailable" => "Không tải được từ máy chủ phát hành chính thức. Kiểm tra mạng rồi thử lại.",
        "timeout" => "Tác vụ hết thời gian chờ. Hãy kiểm tra mạng hoặc thử lại.",
        "digest_mismatch" => "Tệp tải không khớp chữ ký nội dung đã ghim; đã dừng an toàn.",
        "archive_invalid" => "Gói model không hợp lệ; chưa cài đặt.",
        "invalid_path" => "Đường dẫn model không hợp lệ; chưa ghi đè. Giải nén bản ZIP đầy đủ vào thư mục NTFS cục bộ, không qua ổ mạng hay liên kết.",
        "cleanup_incomplete" => "Không thể xác nhận đã dọn tệp tạm. Đóng app rồi thử lại.",
        _ => "Bộ cài không hoàn tất. Đóng app, giải nén lại ZIP đầy đủ và thử lại.",
    }
}
