import { describe, expect, it } from 'vitest';
import { cn } from '../cn';

describe('cn', () => {
  it('自定义 fontSize token 不再吞掉语义文字色', () => {
    const result = cn('bg-primary text-on-primary text-label-md');
    expect(result).toContain('text-on-primary');
    expect(result).toContain('text-label-md');
  });
});
