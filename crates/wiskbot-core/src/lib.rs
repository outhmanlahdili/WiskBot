pub mod error;
pub mod models;
pub mod presets;
pub mod storage;
pub mod validation;

pub use error::{CoreError, ErrorPayload};
pub use models::{
    BotConfig, BotDetails, BotLoadStatus, BotSummary, CreateBotRequest, ExecutionTarget,
    ModelSettings, PermissionMode, RoutineConfig, ScheduleConfig, SeedReport, ToolPermissions,
    UpdateBotConfigRequest, WorkspaceInfo,
};
pub use storage::BotStore;
pub use validation::{sanitize_bot_id, validate_bot_id};
