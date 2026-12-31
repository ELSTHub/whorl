import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { FieldHint, FormField, FormFieldGroup } from '..';

afterEach(cleanup);

describe('FormField & FormFieldGroup', () => {
  it('links label, hint, and error via stable IDs and sets aria-invalid/aria-describedby', () => {
    const { rerender } = render(
      <FormField label="代理主机" hint="支持 IP 或域名" error="">
        <input placeholder="127.0.0.1" />
      </FormField>
    );

    const input = screen.getByLabelText('代理主机');
    const hint = screen.getByText('支持 IP 或域名');
    expect(hint.id).toBeTruthy();
    expect(input).not.toHaveAttribute('aria-invalid');
    expect(input).toHaveAttribute('aria-describedby', hint.id);
    expect(screen.queryByRole('alert')).toBeNull();

    rerender(
      <FormField label="代理主机" hint="支持 IP 或域名" error="请填写代理主机地址">
        <input placeholder="127.0.0.1" />
      </FormField>
    );

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('请填写代理主机地址');
    expect(alert).toHaveAttribute('aria-live', 'assertive');
    expect(alert).toHaveAttribute('aria-atomic', 'true');
    expect(alert.id).toBeTruthy();
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(input.getAttribute('aria-describedby')).toBe(`${hint.id} ${alert.id}`);
  });

  it('binds aria-invalid and aria-describedby across multi-input groups in FormFieldGroup', () => {
    const { rerender } = render(
      <FormFieldGroup error="">
        {({ getInputProps }) => (
          <div>
            <input aria-label="宽" {...getInputProps()} />
            <input aria-label="高" {...getInputProps()} />
          </div>
        )}
      </FormFieldGroup>
    );

    const widthInput = screen.getByLabelText('宽');
    const heightInput = screen.getByLabelText('高');
    expect(widthInput).not.toHaveAttribute('aria-invalid');
    expect(widthInput).not.toHaveAttribute('aria-describedby');

    rerender(
      <FormFieldGroup error="窗口尺寸超出允许范围">
        {({ getInputProps }) => (
          <div>
            <input aria-label="宽" {...getInputProps()} />
            <input aria-label="高" {...getInputProps()} />
          </div>
        )}
      </FormFieldGroup>
    );

    const alert = screen.getByRole('alert');
    expect(alert).toHaveTextContent('窗口尺寸超出允许范围');
    expect(widthInput).toHaveAttribute('aria-invalid', 'true');
    expect(heightInput).toHaveAttribute('aria-invalid', 'true');
    expect(widthInput).toHaveAttribute('aria-describedby', alert.id);
    expect(heightInput).toHaveAttribute('aria-describedby', alert.id);
  });

  it('supports id prop on FieldHint for aria-describedby linkage', () => {
    render(<FieldHint id="custom-hint">提示信息</FieldHint>);
    const hint = screen.getByText('提示信息');
    expect(hint).toHaveAttribute('id', 'custom-hint');
  });
});

it('keeps the label associated with an existing control id', () => {
  const { getByLabelText } = render(<FormField label="Custom"><input id="custom-id" /></FormField>);
  expect(getByLabelText('Custom')).toHaveAttribute('id', 'custom-id');
});
