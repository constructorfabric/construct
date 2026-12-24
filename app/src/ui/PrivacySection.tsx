import {
  Alert,
  Button,
  Card,
  CardContent,
  Heading,
  Item,
  ItemActions,
  ItemContent,
  ItemDescription,
  ItemGroup,
  ItemSeparator,
  ItemTitle,
  NativeSelect,
  NativeSelectOption,
  Switch,
  Text,
} from '@gears-frontx/ui-kit';
import { Lock } from 'lucide-react';
import { useContext, useState } from 'react';
import type { ReactNode } from 'react';
import { t } from '../translation';
import { autoLockMinutes } from '../vault-protocol';
import styles from './app.module.css';
import { VaultCommand } from './queries/vault';
import { ActiveVault } from './VaultSettings';

function intervalName(minutes: number): string {
  if (minutes === 1) return t('Privacy.Minute');
  if (minutes === 60) return t('Privacy.Hour');
  return t('Privacy.Minutes', { count: minutes });
}

function Row({
  id,
  title,
  hint,
  children,
}: {
  readonly id: string;
  readonly title: string;
  readonly hint: string;
  readonly children: ReactNode;
}): ReactNode {
  return (
    <Item size="sm" className={styles.privacyRow}>
      <ItemContent>
        <ItemTitle id={`${id}-label`}>{title}</ItemTitle>
        <ItemDescription id={`${id}-hint`} lineClamp="none">
          {hint}
        </ItemDescription>
      </ItemContent>
      <ItemActions>{children}</ItemActions>
    </Item>
  );
}

export function PrivacySection(): ReactNode {
  const vault = useContext(ActiveVault);
  const vaultCommand = useContext(VaultCommand);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  if (!vault) return null;
  const enabled = vault.privacy?.enabled ?? true;
  const minutes = vault.privacy?.minutes ?? 10;

  // Keep both controls on the agent's confirmed values until macOS accepts the change.
  const save = async (next: boolean, after: number): Promise<void> => {
    setSaving(true);
    setFailed(false);
    const result = await vaultCommand({ action: 'privacy', enabled: next, minutes: after });
    setSaving(false);
    setFailed(
      Boolean(result?.error) ||
        result?.privacy?.enabled !== next ||
        result.privacy.minutes !== after,
    );
  };

  return (
    <Card render={<section aria-labelledby="privacy-section-title" />}>
      <CardContent className={styles.privacyContent}>
        <Heading id="privacy-section-title" typography="heading-2" render={<h2 />}>
          {t('SettingsPage.Tab.privacy')}
        </Heading>
        <Text tone="muted">{t('Privacy.Description')}</Text>
        <ItemGroup className={styles.privacyRows} data-disabled={!enabled || undefined}>
          <Row id="privacy-require" title={t('Privacy.Require')} hint={t('Privacy.RequireHint')}>
            <Switch
              id="privacy-require"
              checked={enabled}
              aria-labelledby="privacy-require-label"
              aria-describedby="privacy-require-hint"
              disabled={saving}
              onCheckedChange={(checked) => void save(checked, minutes)}
            />
          </Row>
          <ItemSeparator />
          <Row id="privacy-idle" title={t('Privacy.Idle')} hint={t('Privacy.IdleHint')}>
            <NativeSelect
              size="sm"
              id="privacy-idle"
              aria-labelledby="privacy-idle-label"
              aria-describedby="privacy-idle-hint"
              value={minutes}
              disabled={!enabled || saving}
              onChange={(event) => void save(enabled, Number(event.target.value))}
            >
              {autoLockMinutes.map((after) => (
                <NativeSelectOption key={after} value={after}>
                  {intervalName(after)}
                </NativeSelectOption>
              ))}
            </NativeSelect>
          </Row>
          <ItemSeparator />
          <Row id="privacy-now" title={t('Privacy.Lock')} hint={t('Privacy.LockHint')}>
            <Button
              id="privacy-now"
              variant="outline"
              size="sm"
              icon={<Lock />}
              aria-describedby="privacy-now-hint"
              disabled={!enabled}
              onClick={() => void vaultCommand({ action: 'lock' })}
            >
              {t('Privacy.Lock')}
            </Button>
          </Row>
        </ItemGroup>
        {failed && (
          <Alert variant="destructive" role="alert">
            {t('Privacy.Failed')}
          </Alert>
        )}
      </CardContent>
    </Card>
  );
}
