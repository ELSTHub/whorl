import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { ProgressBar } from '..';

afterEach(cleanup);

describe('ProgressBar', () => {
  it('renders role="progressbar" with clamped numeric ARIA attributes and accessible name', () => {
    const { rerender } = render(<ProgressBar value={42} label="下载进度" />);
    const bar = screen.getByRole('progressbar', { name: '下载进度' });
    expect(bar).toHaveAttribute('aria-valuemin', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '100');
    expect(bar).toHaveAttribute('aria-valuenow', '42');

    rerender(<ProgressBar value={150} label="下载进度" />);
    expect(bar).toHaveAttribute('aria-valuenow', '100');

    rerender(<ProgressBar value={-10} label="下载进度" />);
    expect(bar).toHaveAttribute('aria-valuenow', '0');
  });

  it('throttles polite status announcements to 25% milestones and stage changes', () => {
    const { rerender } = render(<ProgressBar value={10} label="内核下载" statusText="正在下载" />);
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent('正在下载 0%');

    rerender(<ProgressBar value={24} label="内核下载" statusText="正在下载" />);
    expect(status).toHaveTextContent('正在下载 0%');

    rerender(<ProgressBar value={25} label="内核下载" statusText="正在下载" />);
    expect(status).toHaveTextContent('正在下载 25%');

    rerender(<ProgressBar value={55} label="内核下载" statusText="校验中" />);
    expect(status).toHaveTextContent('校验中 50%');

    rerender(<ProgressBar value={100} label="内核下载" statusText="安装完成" />);
    expect(status).toHaveTextContent('安装完成 100%');
  });
});
