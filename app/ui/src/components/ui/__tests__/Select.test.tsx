import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { Select } from '../Select';

afterEach(() => {
  cleanup();
});

const OPTIONS = [
  { value: 'Asia/Tokyo', label: '东京 (Asia/Tokyo)', keywords: 'jp japan' },
  { value: 'America/Los_Angeles', label: '洛杉矶 (America/Los_Angeles)', keywords: 'us west' },
  { value: 'Europe/London', label: '伦敦 (Europe/London)', keywords: 'uk' }
];

describe('Select', () => {
  it('renders searchable Select with role="combobox" outside role="listbox" and filters/selects options', () => {
    const onValueChange = vi.fn();
    render(
      <Select
        searchable
        aria-label="时区"
        options={OPTIONS}
        placeholder="选择时区"
        onValueChange={onValueChange}
      />
    );

    const trigger = screen.getByRole('button', { name: '时区' });
    expect(trigger).toHaveAttribute('aria-haspopup', 'listbox');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');

    fireEvent.click(trigger);
    expect(trigger).toHaveAttribute('aria-expanded', 'true');

    const combobox = screen.getByRole('combobox', { name: '搜索选项' });
    const listbox = screen.getByRole('listbox');
    expect(listbox.contains(combobox)).toBe(false);
    expect(combobox.contains(listbox)).toBe(false);

    fireEvent.change(combobox, { target: { value: 'japan' } });
    expect(screen.getByRole('option', { name: '东京 (Asia/Tokyo)' })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: '伦敦 (Europe/London)' })).toBeNull();

    fireEvent.click(screen.getByRole('option', { name: '东京 (Asia/Tokyo)' }));
    expect(onValueChange).toHaveBeenCalledWith('Asia/Tokyo');
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
  });

  it('keeps non-searchable Select on Radix Select without a nested combobox input', () => {
    render(
      <Select
        aria-label="协议"
        defaultValue="http"
        options={[
          { value: 'http', label: 'HTTP' },
          { value: 'socks5', label: 'SOCKS5' }
        ]}
      />
    );

    const trigger = screen.getByRole('combobox', { name: '协议' });
    expect(trigger).toBeInTheDocument();
    expect(screen.queryByLabelText('搜索选项')).toBeNull();
  });
});

it('validates required searchable values and skips disabled fields on submit', () => {
  const { container, rerender } = render(<form><Select searchable name="zone" options={OPTIONS} required /></form>);
  const form = container.querySelector('form')!;
  expect(form.checkValidity()).toBe(false);
  rerender(<form><Select searchable name="zone" options={OPTIONS} required disabled value="Asia/Tokyo" /></form>);
  expect(form.checkValidity()).toBe(true);
  expect(new FormData(form).has('zone')).toBe(false);
});
