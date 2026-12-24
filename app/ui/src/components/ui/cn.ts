import { clsx, type ClassValue } from 'clsx';
import { extendTailwindMerge } from 'tailwind-merge';

const customTwMerge = extendTailwindMerge({
  extend: {
    classGroups: {
      'font-size': [
        {
          text: [
            'display-lg', 'headline-lg', 'headline-md',
            'title-md', 'title-sm', 'body-md', 'body-sm',
            'label-lg', 'label-md', 'label-sm', 'mono-md', 'mono-sm',
          ],
        },
      ],
    },
  },
});

export function cn(...inputs: ClassValue[]): string {
  return customTwMerge(clsx(inputs));
}
