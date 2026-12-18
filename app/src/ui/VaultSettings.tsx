import { Alert, Button, NativeSelect, NativeSelectOption } from '@gears-frontx/ui-kit';
import { createContext, useContext, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import { vaultSources } from '../vault-protocol';
import type { Routes, VaultSpace, VaultStatus } from '../vault-protocol';
import { Section } from './components/Section';
import { connectorName } from './connector-name';
import styles from './vault.module.css';

export const ActiveVault = createContext<(VaultStatus & { space: VaultSpace }) | null>(null);

export function VaultSettings(): ReactNode {
  const vault = useContext(ActiveVault);
  const [draft, setDraft] = useState<Routes | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  if (!vault) return null;
  const routes = draft ?? vault.routes;
  const save = async (): Promise<void> => {
    setSaving(true);
    const result = await window.constructAgent
      .memoryVault({ action: 'routes', routes })
      .catch(() => null);
    const ok =
      result &&
      !result.error &&
      result.space === vault.space &&
      vaultSources.every((source) => result.routes[source] === routes[source]);
    setSaving(false);
    setError(!ok);
    if (ok) setDraft(null);
  };
  return (
    <Section
      titleId="memory-spaces-title"
      card
      title={t('Vault.Routes')}
      description={t('Vault.RoutesHint')}
      notice={t('Vault.Binding')}
      actions={
        <Button disabled={saving || draft === null} onClick={() => void save()}>
          {t('Vault.Save')}
        </Button>
      }
    >
      {vaultSources.map((source) => {
        const owner = vault.owners?.[source] ?? vault.routes[source];
        return (
          <label className={styles.row} key={source}>
            {source === 'screen' ? t('CollectionSettingsForm.Screen') : connectorName(source)}
            <NativeSelect
              id={`memory-route-${source}`}
              value={routes[source] ?? ''}
              disabled={saving}
              onChange={(event) => {
                const value = event.target.value;
                const next = { ...routes };
                if (value === 'work' || value === 'personal') next[source] = value;
                else delete next[source];
                setDraft(next);
                setError(false);
              }}
            >
              <NativeSelectOption value="">
                {owner
                  ? t('Vault.OffIn', { space: t(`MemoryPage.Space.${owner}`) })
                  : t('Vault.Unassigned')}
              </NativeSelectOption>
              {(['work', 'personal'] as const).map((space) => (
                <NativeSelectOption
                  key={space}
                  value={space}
                  disabled={owner !== undefined && owner !== space}
                >
                  {t(`MemoryPage.Space.${space}`)}
                </NativeSelectOption>
              ))}
            </NativeSelect>
          </label>
        );
      })}
      {error && (
        <Alert role="alert" variant="destructive">
          {t('Vault.SaveFailed')}
        </Alert>
      )}
    </Section>
  );
}
