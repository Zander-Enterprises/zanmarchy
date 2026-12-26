// Made-up server answers for the Drives and Server screens' tests, one for each
// state docs/hub-api.md names. None of it comes from a real server.
import type {
  Apps,
  AppState,
  BackupDrive,
  DriveState,
  Hardware,
  MainDrive,
  ServerFacts,
  ServerFigures,
  ServerReading,
  Space,
  Drives,
  DrivesReading,
} from "../protocol";

export const CHECKED_AT = "2026-05-30T16:30:00Z";

export const space = (used = 1_500_000_000_000, total = 4_000_000_000_000): Space => ({
  used_bytes: used,
  total_bytes: total,
});

export const hardware = (more: Partial<Hardware> = {}): Hardware => ({
  model: "Slate 2 TB",
  health: "passed",
  temperature_c: 35,
  hours_on: 4280,
  wear_percent: 12,
  ...more,
});

export const mainDrive = (more: Partial<MainDrive> = {}): MainDrive => ({
  name: "System drive",
  hardware: hardware(),
  space: space(400_000_000_000, 1_000_000_000_000),
  ...more,
});

export const backupDrive = (more: Partial<BackupDrive> = {}): BackupDrive => ({
  id: "backup-a",
  name: "Backup A",
  daily_at: "02:30",
  state: "healthy",
  connection: "connected",
  hardware: hardware({ model: "Backup 4 TB" }),
  space: space(),
  last_good_at: "2026-05-30T04:30:00Z",
  last_run: {
    result: "completed",
    reason: null,
    started_at: "2026-05-30T03:00:00Z",
    finished_at: "2026-05-30T04:30:00Z",
  },
  copy: null,
  kept_copies: {
    count: 7,
    oldest_at: "2026-05-23T04:30:00Z",
    newest_at: "2026-05-30T04:30:00Z",
  },
  read_check: { result: "passed", finished_at: "2026-05-24T04:30:00Z" },
  backup_blocked: null,
  ...more,
});

/** One drive in one state, with the other fields as the contract needs them. */
export function driveIn(state: DriveState): BackupDrive {
  switch (state) {
    case "not_set_up":
      return backupDrive({
        state,
        connection: "not_set_up",
        backup_blocked: "not_set_up",
        last_good_at: null,
        last_run: null,
        kept_copies: null,
        read_check: null,
      });
    case "not_connected":
      return backupDrive({ state, connection: "not_connected", backup_blocked: "not_connected" });
    case "failing":
      return backupDrive({ state, hardware: hardware({ health: "failing" }), backup_blocked: "failing" });
    case "read_errors":
      return backupDrive({ state, read_check: { result: "errors_found", finished_at: "2026-05-29T04:30:00Z" } });
    case "copying":
      return backupDrive({
        state,
        copy: { started_at: "2026-05-30T16:00:00Z", progress_percent: 42 },
        backup_blocked: "copy_running",
      });
    case "failed":
      return backupDrive({
        state,
        space: space(4_000_000_000_000, 4_000_000_000_000),
        last_good_at: "2026-05-29T04:30:00Z",
        last_run: {
          result: "failed",
          reason: "no_space",
          started_at: "2026-05-30T15:00:00Z",
          finished_at: "2026-05-30T15:30:00Z",
        },
        backup_blocked: "no_space",
      });
    case "overdue":
      return backupDrive({
        state,
        last_good_at: "2026-05-28T04:30:00Z",
        last_run: {
          result: "completed",
          reason: null,
          started_at: "2026-05-28T03:00:00Z",
          finished_at: "2026-05-28T04:30:00Z",
        },
      });
    case "incomplete":
      return backupDrive({
        state,
        last_run: {
          result: "completed_with_warnings",
          reason: "some_files_unreadable",
          started_at: "2026-05-30T03:00:00Z",
          finished_at: "2026-05-30T04:30:00Z",
        },
      });
    case "unknown":
      return backupDrive({ state, hardware: hardware({ health: "unknown" }) });
    case "healthy":
      return backupDrive();
  }
}

export const drivesWith = (backups: BackupDrive[], main = mainDrive()): Drives => ({
  checked_at: CHECKED_AT,
  main,
  backups,
});

export const drivesReading = (drives = drivesWith([backupDrive()]), age_ms = 1000): DrivesReading => ({
  data: drives,
  age_ms,
});

export const serverFacts = (more: Partial<ServerFacts> = {}): ServerFacts => ({
  checked_at: CHECKED_AT,
  uptime_seconds: 3 * 86_400 + 4 * 3_600 + 12 * 60,
  cpu_percent: 18,
  memory: { used_bytes: 3_200_000_000, total_bytes: 16_000_000_000 },
  disk: { used_bytes: 400_000_000_000, total_bytes: 1_000_000_000_000 },
  gpu: {
    name: "Slate G8",
    used_percent: 27,
    memory: { used_bytes: 1_000_000_000, total_bytes: 8_000_000_000 },
  },
  ...more,
});

const APP_NAMES: Record<AppState, string> = {
  healthy: "Notes",
  restarting: "Mail",
  stopped: "Git",
  unknown: "Photos",
};

export const apps = (states: AppState[]): Apps => ({
  checked_at: CHECKED_AT,
  apps: states.map((state, at) => ({
    id: `app-${at}`,
    name: APP_NAMES[state],
    state,
  })),
});

export const serverReading = (
  server = serverFacts(),
  list = apps(["healthy", "restarting", "stopped", "unknown"]),
  age_ms = 1000,
): ServerReading => ({ data: { server, apps: list } satisfies ServerFigures, age_ms });
