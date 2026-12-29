import { useCommands } from './queries/commands';
import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
  Field,
  FieldGroup,
  FieldLabel,
  NativeSelect,
  NativeSelectOption,
} from '@gears-frontx/ui-kit';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { claudeModels, parseSpendCapText } from '../agent-settings';
import type { ClaudeModelName, FlowModel } from '../agent-settings';
import { t } from '../translation';
import { Section } from './components/Section';
import { TextFieldRow } from './components/TextFieldRow';
import { OutcomeMessage } from './ModelSettingsForm';

/** The name Settings shows for each flow the agent knows; another flow shows as the agent names it. */
const flowNames: Readonly<Record<string, string>> = {
  planner: t('FlowModelsSection.Flow.planner'),
  suggestions: t('FlowModelsSection.Flow.suggestions'),
  labeller: t('FlowModelsSection.Flow.labeller'),
  recommendations: t('FlowModelsSection.Flow.recommendations'),
  session_notes: t('FlowModelsSection.Flow.session_notes'),
  profile: t('FlowModelsSection.Flow.profile'),
  memory_match: t('FlowModelsSection.Flow.memory_match'),
};

const modelNames: Readonly<Record<ClaudeModelName, string>> = {
  opus: 'Opus',
  sonnet: 'Sonnet',
  haiku: 'Haiku',
};

/** The cap as the field shows it: empty is no cap. */
function capText(dollars: number): string {
  return dollars === 0 ? '' : String(dollars);
}

/**
 * The Claude Code model of each of the agent's own tasks, and under them what the background work
 * may spend an hour, under Advanced and closed at first. A choice is saved the moment it is made
 * (the cap, when its field is left) and applies from the next call.
 */
export function FlowModelsSection({
  flowModels,
  spendCap,
  onFlowModels,
  onSpendCap,
}: {
  readonly flowModels: readonly FlowModel[];
  /** Dollars an hour; 0 is no cap. */
  readonly spendCap: number;
  readonly onFlowModels: (flowModels: readonly FlowModel[]) => void;
  readonly onSpendCap: (dollars: number) => void;
}): ReactNode {
  const commands = useCommands();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [typedCap, setTypedCap] = useState(capText(spendCap));
  const [capError, setCapError] = useState<string | null>(null);

  if (flowModels.length === 0) {
    return null;
  }

  const choose = async (flow: string, value: string): Promise<void> => {
    const model = claudeModels.find((name) => name === value);
    if (model === undefined) {
      return;
    }
    setSaving(true);
    const result = await commands.saveFlowModel({ flow, model });
    setSaving(false);
    if (result.ok) {
      setError(null);
      onFlowModels(result.flowModels);
    } else {
      setError(result.error);
    }
  };

  const saveCap = async (): Promise<void> => {
    const dollars = parseSpendCapText(typedCap);
    if (dollars === null) {
      setCapError(t('FlowModelsSection.SpendCap.Invalid'));
      return;
    }
    setCapError(null);
    setTypedCap(capText(dollars));
    if (dollars === spendCap) {
      return;
    }
    setSaving(true);
    const result = await commands.saveSpendCap(dollars);
    setSaving(false);
    if (result.ok) {
      setError(null);
      onSpendCap(result.spendCapUsdPerHour);
    } else {
      setError(result.error);
    }
  };

  return (
    <Section
      titleId="flow-models-title"
      card
      title={t('FlowModelsSection.Title')}
      description={t('FlowModelsSection.Description')}
      after={
        error === null ? null : (
          <OutcomeMessage id="flow-models-error" outcome={{ kind: 'error', text: error }} />
        )
      }
    >
      <Accordion>
        <AccordionItem value="advanced" id="flow-models-advanced">
          <AccordionTrigger>{t('FlowModelsSection.Advanced')}</AccordionTrigger>
          <AccordionContent>
            <FieldGroup>
              {flowModels.map(({ flow, model, defaultModel }) => (
                <Field key={flow}>
                  <FieldLabel htmlFor={`flow-model-${flow}`}>{flowNames[flow] ?? flow}</FieldLabel>
                  <NativeSelect
                    id={`flow-model-${flow}`}
                    value={model}
                    disabled={saving}
                    onChange={(event) => void choose(flow, event.target.value)}
                  >
                    {claudeModels.map((name) => (
                      <NativeSelectOption key={name} value={name}>
                        {name === defaultModel
                          ? t('FlowModelsSection.Default', { model: modelNames[name] })
                          : modelNames[name]}
                      </NativeSelectOption>
                    ))}
                  </NativeSelect>
                </Field>
              ))}
              <TextFieldRow
                id="flow-spend-cap"
                label={t('FlowModelsSection.SpendCap')}
                value={typedCap}
                placeholder="0"
                hint={t('FlowModelsSection.SpendCap.Hint')}
                error={capError ?? undefined}
                disabled={saving}
                onChange={setTypedCap}
                onBlur={() => void saveCap()}
              />
            </FieldGroup>
          </AccordionContent>
        </AccordionItem>
      </Accordion>
    </Section>
  );
}
