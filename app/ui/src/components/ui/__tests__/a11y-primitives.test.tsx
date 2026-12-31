import fs from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import {
  Button,
  Checkbox,
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSub,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
  Select,
  Switch,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger
} from '../index';

afterEach(() => {
  cleanup();
});

describe('Centralized focus ring and hit-area primitives', () => {
  it('defines centralized focus ring, hit-target-24, and forced-colors rules in globals.css', () => {
    const cssPath = path.resolve(__dirname, '../../../styles/globals.css');
    const css = fs.readFileSync(cssPath, 'utf8');

    expect(css).toContain('.hit-target-24');
    expect(css).toContain('min-width: 24px');
    expect(css).toContain('min-height: 24px');
    expect(css).toContain('.focus-ring:focus-visible');
    expect(css).toContain('.focus-ring-inset:focus-visible');
    expect(css).toContain('.focus-ring-within:focus-within');
    expect(css).toContain('.focus-ring-within-inset:focus-within');
    expect(css).toContain('@media (forced-colors: active)');

    const inputFocusBlock = css.slice(
      css.indexOf('input:focus-visible,'),
      css.indexOf('.focus-ring:focus-visible')
    );
    expect(inputFocusBlock).toContain('outline: 2px solid var(--w-brand)');
    expect(inputFocusBlock).not.toContain('outline: none');
  });

  it('Checkbox renders a 24x24px interactive target with centralized focus-ring and indeterminate support', () => {
    const onCheckedChange = vi.fn();
    render(
      <Checkbox
        aria-label="全选"
        checked="indeterminate"
        onCheckedChange={onCheckedChange}
      />
    );
    const cb = screen.getByRole('checkbox', { name: '全选' });
    expect(cb.className).toContain('size-[24px]');
    expect(cb.className).toContain('focus-ring');
    expect(cb.className).not.toContain('focus-visible:outline-none');
    expect(cb).toHaveAttribute('data-state', 'indeterminate');

    fireEvent.click(cb);
    expect(onCheckedChange).toHaveBeenCalledTimes(1);
  });

  it('Switch renders a >=24px tall target with hit-target-24 and centralized focus-ring', () => {
    const onChange = vi.fn();
    render(<Switch aria-label="自动检查" checked={false} onChange={onChange} />);
    const sw = screen.getByRole('switch', { name: '自动检查' });
    expect(sw.className).toContain('min-h-[24px]');
    expect(sw.className).toContain('hit-target-24');
    expect(sw.className).toContain('focus-ring');
    expect(sw.className).not.toContain('focus-visible:outline-none');

    fireEvent.click(sw);
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it('Button size="sm" enforces 24x24px minimum target and uses centralized focus-ring', () => {
    render(<Button size="sm">紧凑操作</Button>);
    const btn = screen.getByRole('button', { name: '紧凑操作' });
    expect(btn.className).toContain('min-h-[24px]');
    expect(btn.className).toContain('min-w-[24px]');
    expect(btn.className).toContain('hit-target-24');
    expect(btn.className).toContain('focus-ring');
    expect(btn.className).not.toContain('focus-visible:outline-none');
  });

  it('TabsTrigger and TabsContent use centralized focus-ring without bare outline-none', () => {
    render(
      <Tabs defaultValue="a">
        <TabsList>
          <TabsTrigger value="a">标签 A</TabsTrigger>
          <TabsTrigger value="b">标签 B</TabsTrigger>
        </TabsList>
        <TabsContent value="a">面板 A 内容</TabsContent>
      </Tabs>
    );
    const tab = screen.getByRole('tab', { name: '标签 A' });
    const panel = screen.getByRole('tabpanel');
    expect(tab.className).toContain('focus-ring');
    expect(tab.className).not.toContain('outline-none');
    expect(panel.className).toContain('focus-ring');
    expect(panel.className).not.toContain('outline-none');
  });

  it('DropdownMenu items use inset focus-ring and stronger surface-highest highlight', () => {
    render(
      <DropdownMenu open>
        <DropdownMenuTrigger asChild>
          <button type="button">打开菜单</button>
        </DropdownMenuTrigger>
        <DropdownMenuContent>
          <DropdownMenuItem>普通选项</DropdownMenuItem>
          <DropdownMenuCheckboxItem checked>复选选项</DropdownMenuCheckboxItem>
          <DropdownMenuRadioGroup value="r1">
            <DropdownMenuRadioItem value="r1">单选选项</DropdownMenuRadioItem>
          </DropdownMenuRadioGroup>
          <DropdownMenuSub>
            <DropdownMenuSubTrigger>子菜单</DropdownMenuSubTrigger>
          </DropdownMenuSub>
        </DropdownMenuContent>
      </DropdownMenu>
    );

    const items = [
      screen.getByRole('menuitem', { name: '普通选项' }),
      screen.getByRole('menuitemcheckbox', { name: '复选选项' }),
      screen.getByRole('menuitemradio', { name: '单选选项' }),
      screen.getByRole('menuitem', { name: '子菜单' })
    ];

    for (const item of items) {
      expect(item.className).toContain('focus-ring-inset');
      expect(item.className).toContain('bg-surface-highest');
      expect(item.className).not.toContain('outline-none');
      expect(item.className).not.toContain('focus:bg-surface-low');
    }
  });

  it('Select searchable trigger uses focus-ring', () => {
    render(
      <Select
        aria-label="选择分组"
        searchable
        options={[
          { value: 'g1', label: '默认分组' },
          { value: 'g2', label: '测试分组' }
        ]}
      />
    );
    const trigger = screen.getByRole('combobox', { name: '选择分组' });
    expect(trigger.className).toContain('focus-ring');
    expect(trigger.className).not.toContain('focus:outline-none');
  });
});
