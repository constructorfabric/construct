import { Alert, Button, Label, RadioGroup, RadioGroupItem, Text } from '@gears-frontx/ui-kit';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { parseHarness } from '../agent-settings';
import type { ClaudeCodeCheck, Harness, ModelSettings } from '../agent-settings';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';
import { ModelSettingsForm } from './ModelSettingsForm';

/** What the Claude Code block knows: a check under way, or how the last one ended. */
type Check =
  | { readonly kind: 'pending' }
  | { readonly kind: 'done'; readonly check: ClaudeCodeCheck };

/**
 * The Model tab: what the chat runs on, and under it the form of the chosen one. The choice is
 * saved the moment it is made and applies from the next answer. Only the chosen one shows its
 * form, so only one is used at a time.
 */
export function ChatHarnessSection({
  harness,
  settings,
  onHarness,
  onSettings,
}: {
  readonly harness: Harness;
  readonly settings: ModelSettings;
  readonly onHarness: (harness: Harness) => void;
  readonly onSettings: (settings: ModelSettings) => void;
}): ReactNode {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const choose = async (value: string): Promise<void> => {
    const next = parseHarness(value);
    if (next === null || next === harness) {
      return;
    }
    setSaving(true);
    const result = await window.constructAgent.saveHarness(next);
    setSaving(false);
    if (result.ok) {
      setError(null);
      onHarness(result.harness);
    } else {
      setError(result.error);
    }
  };

  return (
    <>
      <Section
        titleId="harness-section-title"
        title={t('ChatHarnessSection.Title')}
        description={t('ChatHarnessSection.Description')}
        after={
          error === null ? null : (
            <Alert id="harness-error" className={styles.outcome} variant="destructive" role="alert">
              {t('OutcomeMessage.Refused', { reason: error })}
            </Alert>
          )
        }
      >
        <RadioGroup
          id="harness"
          aria-labelledby="harness-section-title"
          value={harness}
          disabled={saving}
          onValueChange={(value) => void choose(String(value))}
        >
          <Label htmlFor="harness-claude-code">
            <RadioGroupItem id="harness-claude-code" value="claude-code" />
            {t('ChatHarnessSection.ClaudeCode')}
          </Label>
          <Label htmlFor="harness-model">
            <RadioGroupItem id="harness-model" value="model" />
            {t('ChatHarnessSection.Model')}
          </Label>
        </RadioGroup>
      </Section>
      {harness === 'claude-code' ? (
        <ClaudeCodeBlock />
      ) : (
        <ModelSettingsForm settings={settings} onSettings={onSettings} />
      )}
    </>
  );
}

/** Installed or not, the version and the sign-in, as the agent finds them, and a Test. */
function ClaudeCodeBlock(): ReactNode {
  const [check, setCheck] = useState<Check>({ kind: 'pending' });

  const run = async (): Promise<void> => {
    setCheck({ kind: 'pending' });
    setCheck({ kind: 'done', check: await window.constructAgent.checkClaudeCode() });
  };

  // The block shows what Claude Code is as soon as it is chosen; the check spends no tokens.
  useEffect(() => {
    let cancelled = false;
    void window.constructAgent.checkClaudeCode().then((result) => {
      if (!cancelled) {
        setCheck({ kind: 'done', check: result });
      }
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const pending = check.kind === 'pending';
  return (
    <Section
      titleId="claude-code-title"
      title={t('ClaudeCodeBlock.Title')}
      description={t('ClaudeCodeBlock.Description')}
      actions={
        <Button
          id="claude-code-test"
          type="button"
          variant="secondary"
          loading={pending}
          disabled={pending}
          onClick={() => void run()}
        >
          {t('ModelSettingsForm.Test')}
        </Button>
      }
      after={
        <>
          <ClaudeCodeStatus check={check} />
          {check.kind === 'done' && <ClaudeCodeOutcome check={check.check} />}
        </>
      }
    />
  );
}

function ClaudeCodeStatus({ check }: { readonly check: Check }): ReactNode {
  if (check.kind === 'pending') {
    return (
      <Text id="claude-code-status" tone="muted" className={styles.detail}>
        {t('ClaudeCodeBlock.Checking')}
      </Text>
    );
  }
  if (!check.check.ok) {
    return null;
  }
  const { installed, version, signedIn, signedInWith } = check.check.claudeCode;
  const lines = [
    installed
      ? version === undefined
        ? t('ClaudeCodeBlock.Installed')
        : t('ClaudeCodeBlock.InstalledVersion', { version })
      : t('ClaudeCodeBlock.NotInstalledLine'),
    signedIn
      ? t('ClaudeCodeBlock.SignedInWith', { with: signedInWith ?? '' })
      : t('ClaudeCodeBlock.NotSignedInLine'),
  ];
  return (
    <div id="claude-code-status">
      {lines.map((line) => (
        <Text key={line} className={styles.detail}>
          {line}
        </Text>
      ))}
    </div>
  );
}

function ClaudeCodeOutcome({ check }: { readonly check: ClaudeCodeCheck }): ReactNode {
  const { text, ok } = describe(check);
  return (
    <Alert
      id="claude-code-outcome"
      className={styles.outcome}
      variant={ok ? 'default' : 'destructive'}
      role={ok ? 'status' : 'alert'}
    >
      {text}
    </Alert>
  );
}

function describe(check: ClaudeCodeCheck): { readonly text: string; readonly ok: boolean } {
  if (!check.ok) {
    return { text: t('OutcomeMessage.Refused', { reason: check.error }), ok: false };
  }
  const { result, signedInWith, text } = check.claudeCode;
  switch (result) {
    case 'works':
      return { text: t('ClaudeCodeBlock.Works', { with: signedInWith ?? '' }), ok: true };
    case 'not installed':
      return { text: t('ClaudeCodeBlock.NotInstalled'), ok: false };
    case 'not signed in':
      return { text: t('ClaudeCodeBlock.NotSignedIn'), ok: false };
    case 'does not start':
      // The agent's own line, a fixed text that names the reason.
      return { text, ok: false };
  }
}
