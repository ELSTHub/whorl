import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { LiveStatus } from '..';

afterEach(cleanup);

describe('LiveStatus', () => {
  it('keeps a pre-mounted polite status container in the DOM across empty and active states', () => {
    const { container, rerender } = render(<LiveStatus politeness="polite" />);
    const initialNode = screen.getByRole('status');
    expect(initialNode).toHaveAttribute('aria-live', 'polite');
    expect(initialNode).toHaveAttribute('aria-atomic', 'true');
    expect(initialNode).toHaveTextContent('');

    rerender(<LiveStatus politeness="polite">正在加载…</LiveStatus>);
    expect(screen.getByRole('status')).toBe(initialNode);
    expect(container.firstChild).toBe(initialNode);
    expect(initialNode).toHaveTextContent('正在加载…');
  });

  it('keeps an assertive live container mounted and exposes role="alert" when content is active', () => {
    const { container, rerender } = render(<LiveStatus politeness="assertive" />);
    const liveNode = container.firstChild as HTMLElement;
    expect(liveNode).toHaveAttribute('aria-live', 'assertive');
    expect(liveNode).toHaveAttribute('aria-atomic', 'true');
    expect(screen.queryByRole('alert')).toBeNull();

    rerender(<LiveStatus politeness="assertive">网络连接失败</LiveStatus>);
    const alert = screen.getByRole('alert');
    expect(alert).toBe(liveNode);
    expect(alert).toHaveTextContent('网络连接失败');

    rerender(<LiveStatus politeness="assertive" />);
    expect(screen.queryByRole('alert')).toBeNull();
    expect(container.firstChild).toBe(liveNode);
  });

  it('supports visuallyHidden class for screen-reader-only announcements', () => {
    render(<LiveStatus visuallyHidden>已完成</LiveStatus>);
    expect(screen.getByRole('status')).toHaveClass('sr-only');
  });
});
