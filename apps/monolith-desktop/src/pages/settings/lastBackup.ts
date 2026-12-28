// 上次备份时间：后端 db_backup 不回传时间戳，成功后记在本机，供数据分区展示。

export const LAST_BACKUP_STORAGE_KEY = "monolith.last-db-backup-ms";

export function readLastBackupMs(): number | null {
  try {
    const raw = window.localStorage.getItem(LAST_BACKUP_STORAGE_KEY);
    if (!raw) return null;
    const value = Number(raw);
    return Number.isFinite(value) && value > 0 ? value : null;
  } catch {
    return null;
  }
}

export function writeLastBackupMs(ms: number = Date.now()): void {
  try {
    window.localStorage.setItem(LAST_BACKUP_STORAGE_KEY, String(ms));
  } catch {
    /* 存储不可用时分区仍可操作，只是时间戳不会持久化 */
  }
}
