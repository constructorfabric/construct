import { Button, Label, RadioGroup, RadioGroupItem, Text } from '@gears-frontx/ui-kit';
import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { parseHarness } from '../agent-settings';
import type { FlowModel, Harness, ModelSettings } from '../agent-settings';
import type { ClaudeCodeCheck, ClaudeCodeResultName } from '../claude-code-protocol';
import { t } from '../translation';
import styles from './app.module.css';
import { Section } from './components/Section';
import { FlowModelsSection } from './FlowModelsSection';
import { MemoryCheckBlock } from './MemoryCheckBlock';
import { ModelSettingsForm, OutcomeMessage } from './ModelSettingsForm';
import type { Outcome } from './ModelSettingsForm';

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
  flowModels,
  spendCap,
  onHarness,
  onSettings,
  onFlowModels,
  onSpendCap,
}: {
  readonly harness: Harness;
  readonly settings: ModelSettings;
  readonly flowModels: readonly FlowModel[];
  readonly spendCap: number;
  readonly onHarness: (harness: Harness) => void;
  readonly onSettings: (settings: ModelSettings) => void;
  readonly onFlowModels: (flowModels: readonly FlowModel[]) => void;
  readonly onSpendCap: (dollars: number) => void;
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

  // The check runs on the saved model: Claude Code needs nothing saved, an API model needs its key.
  const connected =
    harness === 'claude-code' ||
    (settings.apiKeySet && settings.baseUrl.trim() !== '' && settings.model.trim() !== '');

  return (
    <>
      <Section
        titleId="harness-section-title"
        card
        title={t('ChatHarnessSection.Title')}
        description={t('ChatHarnessSection.Description')}
        after={
          error === null ? null : (
            <OutcomeMessage id="harness-error" outcome={{ kind: 'error', text: error }} />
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
      {harness === 'claude-code' && (
        <>
          <ClaudeCodeBlock />
          <FlowModelsSection
            flowModels={flowModels}
            spendCap={spendCap}
            onFlowModels={onFlowModels}
            onSpendCap={onSpendCap}
          />
        </>
      )}
      {/* Kept mounted while hidden, so what was typed and a Save or Test under way survive a switch. */}
      <div hidden={harness !== 'model'}>
        <ModelSettingsForm settings={settings} onSettings={onSettings} />
      </div>
      <MemoryCheckBlock connected={connected} />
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
      card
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
  const { result, version, signedInWith } = check.check.claudeCode;
  const lines = statusLines(result, version, signedInWith);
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

/**
 * What is known, by how the check ended: of a Claude Code that does not start the sign-in is
 * unknown, so no sign-in line is shown for it.
 */
function statusLines(
  result: ClaudeCodeResultName,
  version: string | undefined,
  signedInWith: string | undefined,
): readonly string[] {
  const installed =
    version === undefined
      ? t('ClaudeCodeBlock.Installed')
      : t('ClaudeCodeBlock.InstalledVersion', { version });
  switch (result) {
    case 'works':
      return [installed, t('ClaudeCodeBlock.SignedInWith', { with: signedInWith ?? '' })];
    case 'not signed in':
      return [installed, t('ClaudeCodeBlock.NotSignedInLine')];
    case 'not installed':
      return [t('ClaudeCodeBlock.NotInstalledLine')];
    case 'does not start':
      return [installed];
  }
}

function ClaudeCodeOutcome({ check }: { readonly check: ClaudeCodeCheck }): ReactNode {
  return <OutcomeMessage id="claude-code-outcome" outcome={describe(check)} />;
}

function describe(check: ClaudeCodeCheck): Outcome {
  if (!check.ok) {
    return { kind: 'error', text: check.error };
  }
  const { result, signedInWith, text } = check.claudeCode;
  switch (result) {
    case 'works':
      return {
        kind: 'text',
        text: t('ClaudeCodeBlock.Works', { with: signedInWith ?? '' }),
        ok: true,
      };
    case 'not installed':
      return { kind: 'text', text: t('ClaudeCodeBlock.NotInstalled'), ok: false };
    case 'not signed in':
      return { kind: 'text', text: t('ClaudeCodeBlock.NotSignedIn'), ok: false };
    case 'does not start':
      // The agent's own line, a fixed text that names the reason.
      return { kind: 'text', text, ok: false };
  }
}
