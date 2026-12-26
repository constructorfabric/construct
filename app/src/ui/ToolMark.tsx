import { Sparkles } from 'lucide-react';
import type { ReactNode } from 'react';
import styles from './app.module.css';
import { aiToolsSource, learnedSourceName } from './connector-name';
import { toolBrand } from './tool-brand';
import type { ToolKey } from './tool-brand';

function isToolKey(key: string): key is ToolKey {
  return Object.hasOwn(toolBrand, key);
}

/**
 * The round mark before a tool's name: its own letters on its colour, as Settings draws them, or
 * the first letter of a tool the app has no mark for. A tool goes by its key or by its name.
 */
export function ToolMark({ tool }: { readonly tool: string }): ReactNode {
  const key = tool.toLocaleLowerCase().replaceAll(' ', '-');
  const brand = isToolKey(key) ? toolBrand[key] : null;
  return (
    <span
      className={styles.sourceMark}
      style={brand === null ? undefined : { background: brand.color, color: '#fff' }}
      aria-hidden="true"
    >
      {tool === aiToolsSource ? (
        <Sparkles />
      ) : (
        (brand?.mark ?? learnedSourceName(tool).charAt(0).toLocaleUpperCase())
      )}
    </span>
  );
}
