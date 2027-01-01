import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { ScrollArea } from '../ScrollArea';

describe('ScrollArea', () => {
  it('applies whorl-scroll custom scrollbar classes and flex min-h-0', () => {
    const { container } = render(
      <ScrollArea className="px-5">
        <div>item</div>
      </ScrollArea>
    );
    const el = container.firstElementChild as HTMLElement;
    expect(el.className).toContain('whorl-scroll');
    expect(el.className).toContain('overflow-y-auto');
    expect(el.className).toContain('min-h-0');
    expect(el.className).toContain('px-5');
  });

  it('supports both-axis scrolling via axis="both"', () => {
    const { container } = render(<ScrollArea axis="both" />);
    const el = container.firstElementChild as HTMLElement;
    expect(el.className).toContain('overflow-auto');
    expect(el.className).not.toContain('overflow-x-hidden');
  });

  it('supports responsive natural-height expansion via responsive prop', () => {
    const { container } = render(<ScrollArea responsive />);
    const el = container.firstElementChild as HTMLElement;
    expect(el.className).toContain('whorl-scroll');
    expect(el.className).toContain('whorl-scroll-responsive');
    expect(el.className).not.toContain('overflow-y-auto');
  });
});
