import {
  Accordion,
  AccordionContent,
  AccordionItem,
  AccordionTrigger,
  Field,
  FieldLabel,
  NativeSelect,
  NativeSelectOption,
} from '@gears-frontx/ui-kit';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { claudeModels } from '../agent-settings';
import type { ClaudeModelName, FlowModel } from '../agent-settings';
import { t } from '../translation';
import { Section } from './components/Section';
import { OutcomeMessage } from './ModelSettingsForm';

/** The name Settings shows for each flow the agent knows; another flow shows as the agent names it. */
const flowNames: Readonly<Record<string, string>> = {
  planner: t('FlowModelsSection.Flow.planner'),
  suggestions: t('FlowModelsSection.Flow.suggestions'),
  labeller: t('FlowModelsSection.Flow.labeller'),
  recommendations: t('FlowModelsSection.Flow.recommendations'),
  session_notes: t('FlowModelsSection.Flow.session_notes'),
  memory_match: t('FlowModelsSection.Flow.memory_match'),
};

const modelNames: Readonly<Record<ClaudeModelName, string>> = {
  opus: 'Opus',
  sonnet: 'Sonnet',
  haiku: 'Haiku',
};

/**
 * The Claude Code model of each of the agent's own tasks, under Advanced and closed at first. A
 * choice is saved the moment it is made and applies from the task's next call.
 */
export function FlowModelsSection({
  flowModels,
  onFlowModels,
}: {
  readonly flowModels: readonly FlowModel[];
  readonly onFlowModels: (flowModels: readonly FlowModel[]) => void;
}): ReactNode {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (flowModels.length === 0) {
    return null;
  }

  const choose = async (flow: string, value: string): Promise<void> => {
    const model = claudeModels.find((name) => name === value);
    if (model === undefined) {
      return;
    }
    setSaving(true);
    const result = await window.constructAgent.saveFlowModel({ flow, model });
    setSaving(false);
    if (result.ok) {
      setError(null);
      onFlowModels(result.flowModels);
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
          </AccordionContent>
        </AccordionItem>
      </Accordion>
    </Section>
  );
}
