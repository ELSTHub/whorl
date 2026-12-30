import { useState } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { SegmentedControl } from '../SegmentedControl';

afterEach(() => {
  cleanup();
});

function ControlledSegmented({
  initial = 'a',
  disableMiddle = false
}: {
  initial?: 'a' | 'b' | 'c';
  disableMiddle?: boolean;
}) {
  const [val, setVal] = useState<'a' | 'b' | 'c'>(initial);
  return (
    <div>
      <span id="seg-label">显示模式</span>
      <SegmentedControl
        value={val}
        onChange={setVal}
        aria-labelledby="seg-label"
        options={[
          { value: 'a', label: '选项 A' },
          { value: 'b', label: '选项 B', disabled: disableMiddle },
          { value: 'c', label: '选项 C' }
        ]}
      />
    </div>
  );
}

describe('SegmentedControl', () => {
  it('exposes radiogroup, radio aria-checked, roving tabIndex, and updates selection with arrow keys', () => {
    render(<ControlledSegmented />);

    const group = screen.getByRole('radiogroup', { name: '显示模式' });
    expect(group).toBeInTheDocument();

    const optA = screen.getByRole('radio', { name: '选项 A' });
    const optB = screen.getByRole('radio', { name: '选项 B' });
    const optC = screen.getByRole('radio', { name: '选项 C' });

    expect(optA).toHaveAttribute('aria-checked', 'true');
    expect(optA).toHaveAttribute('tabindex', '0');
    expect(optB).toHaveAttribute('aria-checked', 'false');
    expect(optB).toHaveAttribute('tabindex', '-1');
    expect(optC).toHaveAttribute('tabindex', '-1');

    optA.focus();
    fireEvent.keyDown(optA, { key: 'ArrowRight' });
    expect(optB).toHaveAttribute('aria-checked', 'true');
    expect(optB).toHaveAttribute('tabindex', '0');
    expect(optA).toHaveAttribute('aria-checked', 'false');
    expect(optA).toHaveAttribute('tabindex', '-1');
    expect(document.activeElement).toBe(optB);

    fireEvent.keyDown(optB, { key: 'ArrowRight' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);

    // Wraps around from last to first
    fireEvent.keyDown(optC, { key: 'ArrowRight' });
    expect(optA).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optA);

    // ArrowLeft wraps around from first to last
    fireEvent.keyDown(optA, { key: 'ArrowLeft' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);

    // Home / End keys
    fireEvent.keyDown(optC, { key: 'Home' });
    expect(optA).toHaveAttribute('aria-checked', 'true');
    fireEvent.keyDown(optA, { key: 'End' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
  });

  it('skips disabled options during arrow-key navigation', () => {
    render(<ControlledSegmented disableMiddle />);
    const optA = screen.getByRole('radio', { name: '选项 A' });
    const optC = screen.getByRole('radio', { name: '选项 C' });

    optA.focus();
    fireEvent.keyDown(optA, { key: 'ArrowRight' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);
  });
});
