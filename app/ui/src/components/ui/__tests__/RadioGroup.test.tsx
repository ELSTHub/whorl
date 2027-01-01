import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { RadioGroup, RadioGroupItem } from '../RadioGroup';

afterEach(() => {
  cleanup();
});

function ControlledRadioGroup({
  initial,
  groupDisabled = false,
  disabledItems = []
}: {
  initial?: string;
  groupDisabled?: boolean;
  disabledItems?: string[];
}) {
  const [val, setVal] = useState<string | undefined>(initial);
  return (
    <RadioGroup
      value={val}
      onValueChange={setVal}
      disabled={groupDisabled}
      aria-label="协议选择"
    >
      <RadioGroupItem value="a" disabled={disabledItems.includes('a')}>
        选项 A
      </RadioGroupItem>
      <RadioGroupItem value="b" disabled={disabledItems.includes('b')}>
        选项 B
      </RadioGroupItem>
      <RadioGroupItem value="c" disabled={disabledItems.includes('c')}>
        选项 C
      </RadioGroupItem>
    </RadioGroup>
  );
}

describe('RadioGroup', () => {
  it('supports roving tabIndex and ArrowRight/ArrowLeft/ArrowDown/ArrowUp/Home/End navigation with wrap-around', () => {
    render(<ControlledRadioGroup initial="a" />);

    const group = screen.getByRole('radiogroup', { name: '协议选择' });
    expect(group).toBeInTheDocument();

    const optA = screen.getByRole('radio', { name: '选项 A' });
    const optB = screen.getByRole('radio', { name: '选项 B' });
    const optC = screen.getByRole('radio', { name: '选项 C' });

    expect(optA).toHaveAttribute('aria-checked', 'true');
    expect(optA).toHaveAttribute('tabindex', '0');
    expect(optB).toHaveAttribute('aria-checked', 'false');
    expect(optB).toHaveAttribute('tabindex', '-1');
    expect(optC).toHaveAttribute('aria-checked', 'false');
    expect(optC).toHaveAttribute('tabindex', '-1');
    expect(optA.className).toContain('focus-visible:ring-2');

    optA.focus();
    fireEvent.keyDown(optA, { key: 'ArrowRight' });
    expect(optB).toHaveAttribute('aria-checked', 'true');
    expect(optB).toHaveAttribute('tabindex', '0');
    expect(optA).toHaveAttribute('tabindex', '-1');
    expect(document.activeElement).toBe(optB);

    fireEvent.keyDown(optB, { key: 'ArrowDown' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);

    // Wrap-around forward
    fireEvent.keyDown(optC, { key: 'ArrowRight' });
    expect(optA).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optA);

    // Wrap-around backward via ArrowLeft
    fireEvent.keyDown(optA, { key: 'ArrowLeft' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);

    // Backward via ArrowUp
    fireEvent.keyDown(optC, { key: 'ArrowUp' });
    expect(optB).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optB);

    // Home and End
    fireEvent.keyDown(optB, { key: 'Home' });
    expect(optA).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optA);

    fireEvent.keyDown(optA, { key: 'End' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);
  });

  it('gives tabIndex=0 to the first enabled option when none is checked', () => {
    render(<ControlledRadioGroup disabledItems={['a']} />);

    const optA = screen.getByRole('radio', { name: '选项 A' });
    const optB = screen.getByRole('radio', { name: '选项 B' });
    const optC = screen.getByRole('radio', { name: '选项 C' });

    expect(optA).toBeDisabled();
    expect(optA).toHaveAttribute('tabindex', '-1');
    expect(optB).toHaveAttribute('tabindex', '0');
    expect(optC).toHaveAttribute('tabindex', '-1');
  });

  it('skips disabled items during arrow-key, Home, and End navigation', () => {
    render(<ControlledRadioGroup initial="a" disabledItems={['b']} />);

    const optA = screen.getByRole('radio', { name: '选项 A' });
    const optB = screen.getByRole('radio', { name: '选项 B' });
    const optC = screen.getByRole('radio', { name: '选项 C' });

    expect(optB).toBeDisabled();
    optA.focus();

    fireEvent.keyDown(optA, { key: 'ArrowRight' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);

    fireEvent.keyDown(optC, { key: 'ArrowLeft' });
    expect(optA).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optA);

    fireEvent.keyDown(optA, { key: 'End' });
    expect(optC).toHaveAttribute('aria-checked', 'true');
    expect(document.activeElement).toBe(optC);
  });

  it('blocks clicks and arrow-key navigation when the group is disabled', () => {
    const onValueChange = vi.fn();
    render(
      <RadioGroup value="a" disabled onValueChange={onValueChange} aria-label="锁定协议">
        <RadioGroupItem value="a">选项 A</RadioGroupItem>
        <RadioGroupItem value="b">选项 B</RadioGroupItem>
      </RadioGroup>
    );

    const optA = screen.getByRole('radio', { name: '选项 A' });
    const optB = screen.getByRole('radio', { name: '选项 B' });

    expect(optA).toBeDisabled();
    expect(optB).toBeDisabled();
    expect(optA).toHaveAttribute('tabindex', '-1');
    expect(optB).toHaveAttribute('tabindex', '-1');

    fireEvent.click(optB);
    fireEvent.keyDown(optA, { key: 'ArrowRight' });
    fireEvent.keyDown(optA, { key: 'End' });

    expect(onValueChange).not.toHaveBeenCalled();
    expect(optA).toHaveAttribute('aria-checked', 'true');
    expect(optB).toHaveAttribute('aria-checked', 'false');
  });
});
