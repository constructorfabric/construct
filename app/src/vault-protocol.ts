export const VAULT_CHANNEL = 'memory:vault';
export const VAULT_CHANGED = 'memory:vault-changed';

export const vaultSources = ['claude-code', 'codex', 'chatgpt', 'claude-app', 'screen'] as const;
export type VaultSpace = 'work' | 'personal';
export const autoLockMinutes = [1, 5, 10, 30, 60] as const;
export interface VaultPrivacy {
  readonly enabled: boolean;
  readonly asked: boolean;
  readonly minutes: number;
}
export type Routes = Partial<Record<(typeof vaultSources)[number], VaultSpace>>;
export interface VaultStatus {
  readonly state: 'locked' | 'unlocking' | 'unlocked' | 'locking' | 'error';
  readonly space: VaultSpace | 'review' | null;
  readonly migration: boolean;
  readonly privacy?: VaultPrivacy;
  readonly existing?: boolean;
  readonly routes: Routes;
  readonly owners?: Routes;
  readonly archive?: boolean;
  readonly archivePath?: string;
  readonly error?: string;
}
export type VaultAction =
  | { action: 'status' | 'lock' | 'migrate' | 'review' }
  | { action: 'unlock'; space: VaultSpace }
  | { action: 'privacy'; enabled: boolean; minutes: number }
  | { action: 'routes'; routes: Routes };
export interface VaultApi {
  readonly memoryVault: (input: VaultAction) => Promise<VaultStatus | null>;
  readonly onVaultChanged: (notify: (status: VaultStatus) => void) => () => void;
}
