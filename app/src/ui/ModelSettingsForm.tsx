import { events } from './queries/bridge';
import { useProgressListener } from './queries/settings';
import { useCommands } from './queries/commands';
import { Alert, Button } from '@gears-frontx/ui-kit';
import { Check, Plug, Trash2 } from 'lucide-react';
import { useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
import { DEFAULT_BASE_URL, DEFAULT_MODEL } from '../agent-settings';
import type { ModelInput, ModelSettings, ModelTestResult } from '../agent-settings';
import { t } from '../translation';
import styles from './app.module.css';
import { CheckList } from './CheckList';
import { Section } from './components/Section';
import { TextFieldRow } from './components/TextFieldRow';
import { withProgress } from './check-reasons';
import type { CheckRow } from './check-reasons';

/** Shown in the empty key field of a saved key. The key itself never reaches the window. */
const savedKeyDots = '••••••••';

type Busy = 'saving' | 'testing' | 'removing' | null;

export type Outcome =
  | { readonly kind: 'saved' }
  /** A text of the caller's own, such as the answer of a Claude Code check. */
  | { readonly kind: 'text'; readonly text: string; readonly ok: boolean }
  | { readonly kind: 'key-removed' }
  | { readonly kind: 'test'; readonly result: ModelTestResult }
  | { readonly kind: 'error'; readonly text: string };

type FormValues = {
  readonly baseUrl: string;
  readonly model: string;
  readonly apiKey: string;
  readonly keyHeader: string;
};

type Required = 'baseUrl' | 'model';

function formValues(settings: ModelSettings): FormValues {
  return {
    baseUrl: settings.baseUrl === '' ? DEFAULT_BASE_URL : settings.baseUrl,
    model: settings.model === '' ? DEFAULT_MODEL : settings.model,
    apiKey: '',
    keyHeader: settings.keyHeader,
  };
}

/** A key field nobody touched sends no key, so the agent keeps the saved one. */
function modelInput(values: FormValues): ModelInput {
  const base = {
    baseUrl: values.baseUrl.trim(),
    model: values.model.trim(),
    keyHeader: values.keyHeader.trim(),
  };
  return values.apiKey === '' ? base : { ...base, apiKey: values.apiKey };
}

export function ModelSettingsForm({
  settings,
  onSettings,
}: {
  readonly settings: ModelSettings;
  readonly onSettings: (settings: ModelSettings) => void;
}): ReactNode {
  const track = useProgressListener();
  const commands = useCommands();
  const [values, setValues] = useState<FormValues>(() => formValues(settings));
  // A field shows its error once it was edited, left, or a Save was tried.
  const [touched, setTouched] = useState<ReadonlySet<Required>>(new Set());
  const [busy, setBusy] = useState<Busy>(null);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  // The checks of the last Test; they stay on the page with its outcome.
  const [rows, setRows] = useState<readonly CheckRow[] | null>(null);

  const touch = (...names: Required[]): void => {
    setTouched((current) => new Set([...current, ...names]));
  };
  const edit = (name: keyof FormValues, value: string): void => {
    setValues((current) => ({ ...current, [name]: value }));
    if (name !== 'apiKey' && name !== 'keyHeader') {
      touch(name);
    }
  };
  const errorOf = (name: Required): string | undefined =>
    touched.has(name) && values[name].trim() === '' ? t('ModelSettingsForm.Required') : undefined;

  const save = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    touch('baseUrl', 'model');
    if (values.baseUrl.trim() === '' || values.model.trim() === '') {
      return;
    }
    setBusy('saving');
    setOutcome(null);
    setRows(null);
    const result = await commands.saveModel(modelInput(values));
    setBusy(null);
    if (result.ok) {
      // The typed key leaves the form here; the window keeps only "a key is set".
      setValues(formValues(result.model));
      setTouched(new Set());
      onSettings(result.model);
      setOutcome({ kind: 'saved' });
    } else {
      setOutcome({ kind: 'error', text: result.error });
    }
  };

  const test = async (): Promise<void> => {
    setBusy('testing');
    setOutcome(null);
    setRows(null);
    const stopListening = track(
      events().onTestProgress((progress) => {
        setRows((current) => withProgress(current ?? [], progress));
      }),
    );
    let result: ModelTestResult;
    try {
      result = await commands.testModel(modelInput(values));
    } finally {
      stopListening();
    }
    setBusy(null);
    // A failed Test has no checks; one that did not finish leaves no row waiting.
    setRows(
      result.checks.length > 0 ? result.checks.map((check) => ({ name: check.name, check })) : null,
    );
    setOutcome({ kind: 'test', result });
  };

  const removeKey = async (): Promise<void> => {
    setBusy('removing');
    setOutcome(null);
    setRows(null);
    const result = await commands.removeKey();
    setBusy(null);
    if (result.ok) {
      setValues((current) => ({ ...current, apiKey: '' }));
      onSettings(result.model);
      setOutcome({ kind: 'key-removed' });
    } else {
      setOutcome({ kind: 'error', text: result.error });
    }
  };

  return (
    <Section
      titleId="model-section-title"
      card
      hideTitle
      title={t('ModelSettingsForm.Title')}
      onSubmit={(event) => void save(event)}
      actions={
        <>
          <Button
            id="model-save"
            icon={<Check />}
            type="submit"
            loading={busy === 'saving'}
            disabled={busy !== null}
          >
            {t('ModelSettingsForm.Save')}
          </Button>
          <Button
            id="model-test"
            icon={<Plug />}
            type="button"
            variant="secondary"
            loading={busy === 'testing'}
            disabled={busy !== null}
            onClick={() => void test()}
          >
            {t('ModelSettingsForm.Test')}
          </Button>
          {settings.apiKeySet && (
            <Button
              id="model-remove-key"
              icon={<Trash2 />}
              type="button"
              variant="destructive"
              loading={busy === 'removing'}
              disabled={busy !== null}
              onClick={() => void removeKey()}
            >
              {t('ModelSettingsForm.RemoveKey')}
            </Button>
          )}
        </>
      }
      after={
        <>
          {rows !== null && <CheckList rows={rows} />}
          {outcome !== null && <OutcomeMessage id="model-outcome" outcome={outcome} />}
        </>
      }
    >
      <TextFieldRow
        id="model-base-url"
        label={t('ModelSettingsForm.Address')}
        value={values.baseUrl}
        error={errorOf('baseUrl')}
        disabled={busy !== null}
        onChange={(value) => edit('baseUrl', value)}
        onBlur={() => touch('baseUrl')}
      />
      <TextFieldRow
        id="model-name"
        label={t('ModelSettingsForm.Model')}
        value={values.model}
        error={errorOf('model')}
        disabled={busy !== null}
        onChange={(value) => edit('model', value)}
        onBlur={() => touch('model')}
      />
      <TextFieldRow
        id="model-api-key"
        label={t('ModelSettingsForm.ApiKey')}
        type="password"
        value={values.apiKey}
        placeholder={settings.apiKeySet ? savedKeyDots : undefined}
        hint={settings.apiKeySet ? t('ModelSettingsForm.KeySavedHint') : undefined}
        disabled={busy !== null}
        onChange={(value) => edit('apiKey', value)}
      />
      <TextFieldRow
        id="model-key-header"
        label={t('ModelSettingsForm.KeyHeader')}
        value={values.keyHeader}
        placeholder="Authorization"
        hint={t('ModelSettingsForm.KeyHeaderHint')}
        disabled={busy !== null}
        onChange={(value) => edit('keyHeader', value)}
      />
    </Section>
  );
}

export function OutcomeMessage({
  id,
  outcome,
}: {
  readonly id: string;
  readonly outcome: Outcome;
}): ReactNode {
  const { text, ok } = describe(outcome);
  return (
    <Alert
      id={id}
      className={styles.outcome}
      variant={ok ? 'default' : 'destructive'}
      role={ok ? 'status' : 'alert'}
    >
      {text}
    </Alert>
  );
}

type Description = { readonly text: string; readonly ok: boolean };

function describe(outcome: Outcome): Description {
  switch (outcome.kind) {
    case 'saved':
      return { text: t('OutcomeMessage.Saved'), ok: true };
    case 'key-removed':
      return { text: t('OutcomeMessage.KeyRemoved'), ok: true };
    case 'text':
      return { text: outcome.text, ok: outcome.ok };
    case 'error':
      return { text: t('OutcomeMessage.Refused', { reason: outcome.text }), ok: false };
    case 'test':
      return describeTest(outcome.result);
  }
}

function describeTest(result: ModelTestResult): Description {
  switch (result.result) {
    case 'works':
      return { text: t('OutcomeMessage.Works', { answer: result.text }), ok: true };
    case 'key refused':
      return { text: t('OutcomeMessage.KeyRefused'), ok: false };
    case 'model not found':
      return { text: t('OutcomeMessage.ModelNotFound'), ok: false };
    case 'unreachable':
      return { text: t('OutcomeMessage.Unreachable'), ok: false };
    case 'timeout':
      return { text: t('OutcomeMessage.Timeout'), ok: false };
    case 'error':
      return { text: t('OutcomeMessage.Status', { status: result.status }), ok: false };
    case 'tools refused':
      return { text: t('OutcomeMessage.ToolsRefused'), ok: false };
    case 'no tool call':
      return { text: t('OutcomeMessage.NoToolCall'), ok: false };
    case 'bad tool call':
      return { text: t('OutcomeMessage.BadToolCall'), ok: false };
    case 'wrong answer':
      return { text: t('OutcomeMessage.WrongAnswer'), ok: false };
    case 'failed':
      return { text: t('OutcomeMessage.Refused', { reason: result.error }), ok: false };
  }
}
