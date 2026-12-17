export type ExecutionTarget = "local" | "remote";

export type PermissionMode = "deny" | "ask" | "allow";

export interface ModelSettings {
  provider: string;
  model_id: string;
  base_url: string | null;
  temperature: number;
}

export interface ToolPermissions {
  read_files: boolean;
  write_files: PermissionMode;
  shell_exec: PermissionMode;
  network: boolean;
}

export interface RoutineConfig {
  id: string;
  name: string;
  prompt: string;
  cron: string;
  enabled: boolean;
  last_run_at: string | null;
}

export interface ScheduleConfig {
  enabled: boolean;
  catch_up_missed: boolean;
  last_run_at: string | null;
  routines: RoutineConfig[];
}

export interface BotConfig {
  schema_version: number;
  id: string;
  name: string;
  avatar_id: string;
  description: string;
  role: string;
  execution_target: ExecutionTarget;
  model: ModelSettings;
  permissions: ToolPermissions;
  schedule: ScheduleConfig;
  created_at: string;
  updated_at: string;
}

export type BotLoadStatus =
  | { kind: "ok" }
  | { kind: "invalid_config"; message: string };

export interface BotSummary {
  id: string;
  name: string;
  avatar_id: string;
  description: string;
  role: string;
  execution_target: ExecutionTarget;
  status: BotLoadStatus;
  updated_at: string;
  folder_path: string;
}

export interface BotDetails {
  id: string;
  folder_path: string;
  status: BotLoadStatus;
  config: BotConfig | null;
  raw_config: string;
  skill_md: string;
  memory_md: string;
  has_skill_md: boolean;
  has_memory_md: boolean;
}

export interface CreateBotRequest {
  name: string;
  id?: string | null;
  avatar_id?: string | null;
  description?: string | null;
  role?: string | null;
  execution_target?: ExecutionTarget | null;
}

export interface UpdateBotConfigRequest {
  name: string;
  avatar_id: string;
  description: string;
  role: string;
  execution_target: ExecutionTarget;
  model: ModelSettings;
  permissions: ToolPermissions;
  schedule: ScheduleConfig;
}

export interface WorkspaceInfo {
  data_dir: string;
  bots_dir: string;
}

export interface ErrorPayload {
  code: string;
  message: string;
  details?: string | null;
}

export type InspectorTab = "details" | "skill" | "memory" | "config";
