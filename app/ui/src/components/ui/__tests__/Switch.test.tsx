import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { Switch } from '../Switch';

afterEach(() => {
  cleanup();
});

describe('Switch', () => {
  it('binds visible label via aria-labelledby and description via aria-describedby', () => {
    const onChange = vi.fn();
    render(
      <Switch
        checked={false}
        onChange={onChange}
        label="启用指纹噪声"
        description="降低跨窗口关联风险"
      />
    );

    const sw = screen.getByRole('switch', { name: '启用指纹噪声' });
    expect(sw).toHaveAttribute('aria-checked', 'false');
    expect(sw).toHaveAccessibleDescription('降低跨窗口关联风险');

    const labelledBy = sw.getAttribute('aria-labelledby');
    const describedBy = sw.getAttribute('aria-describedby');
    expect(labelledBy).toBeTruthy();
    expect(describedBy).toBeTruthy();
    expect(document.getElementById(labelledBy!)?.textContent).toBe('启用指纹噪声');
    expect(document.getElementById(describedBy!)?.textContent).toBe('降低跨窗口关联风险');

    fireEvent.click(sw);
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it('preserves caller aria-label when label prop is absent', () => {
    render(<Switch checked aria-label="全部扩展" />);
    const sw = screen.getByRole('switch', { name: '全部扩展' });
    expect(sw).toHaveAttribute('aria-checked', 'true');
    expect(sw).not.toHaveAttribute('aria-labelledby');
    expect(sw).not.toHaveAttribute('aria-describedby');
  });
});
