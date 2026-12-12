import React, { useMemo, useState } from 'react';
import { AlertCircle, Check, Search } from 'lucide-react';

interface ChoiceItem {
  id: string;
  label: string;
}

interface ChannelMultiSelectProps {
  id: string;
  label: string;
  choices: ChoiceItem[];
  selectedIds: string[];
  orphanedIds: string[];
  onChange: (nextIds: string[]) => void;
}

export const ChannelMultiSelect: React.FC<ChannelMultiSelectProps> = ({
  id,
  label,
  choices,
  selectedIds,
  orphanedIds,
  onChange,
}) => {
  const [filter, setFilter] = useState('');
  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);

  const filteredChoices = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return choices;
    return choices.filter((c) => c.label.toLowerCase().includes(q));
  }, [choices, filter]);

  const toggleId = (targetId: string) => {
    if (selectedSet.has(targetId)) {
      onChange(selectedIds.filter((item) => item !== targetId));
    } else {
      onChange([...selectedIds, targetId]);
    }
  };

  return (
    <div className="rounded-lg border border-[var(--line-strong)] bg-[#211c23]">
      <div className="flex items-center justify-between gap-2 border-b border-[var(--line)] px-3 py-2">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <Search className="h-3.5 w-3.5 shrink-0 text-[var(--muted)]" aria-hidden="true" />
          <input
            type="search"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder={`Filter ${label.toLowerCase()}…`}
            aria-label={`Filter ${label}`}
            className="w-full min-w-0 bg-transparent text-xs text-[var(--ink)] placeholder:text-[var(--muted)] focus:outline-none"
          />
        </div>
        <span className="font-mono-tabular shrink-0 text-[11px] text-[var(--muted)]">
          {selectedIds.length} selected
        </span>
      </div>

      <div
        id={id}
        role="group"
        aria-label={label}
        className="max-h-40 divide-y divide-[var(--line)]/60 overflow-y-auto"
      >
        {filteredChoices.length === 0 ? (
          <p className="px-3 py-3 text-xs text-[var(--muted)]">No matching options.</p>
        ) : (
          filteredChoices.map((choice) => {
            const checked = selectedSet.has(choice.id);
            return (
              <label
                key={choice.id}
                className="flex min-h-10 cursor-pointer items-center justify-between gap-3 px-3 py-2 text-xs transition-colors hover:bg-white/[0.03]"
              >
                <span className={checked ? 'font-medium text-[var(--ink)]' : 'text-[var(--ink-secondary)]'}>
                  {choice.label}
                </span>
                <span className="relative flex h-4 w-4 shrink-0 items-center justify-center">
                  <input
                    type="checkbox"
                    checked={checked}
                    onChange={() => toggleId(choice.id)}
                    className="peer sr-only"
                  />
                  <span
                    aria-hidden="true"
                    className={`flex h-4 w-4 items-center justify-center rounded border transition-colors peer-focus-visible:ring-2 peer-focus-visible:ring-[var(--accent)] ${
                      checked
                        ? 'border-[var(--accent)] bg-[var(--accent)] text-[var(--accent-ink)]'
                        : 'border-[var(--line-strong)] bg-[#171513]'
                    }`}
                  >
                    {checked && <Check className="h-3 w-3 stroke-[3]" />}
                  </span>
                </span>
              </label>
            );
          })
        )}
      </div>

      {orphanedIds.length > 0 && (
        <div className="flex items-start gap-2 border-t border-[var(--line)] bg-[#2a1f1e] px-3 py-2 text-xs text-[var(--warning)]">
          <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <span>
            Removed on Discord: {orphanedIds.join(', ')}. Saving will clean up deleted IDs.
          </span>
        </div>
      )}
    </div>
  );
};
