import { defineCollection } from 'astro:content';
import { glob } from 'astro/loaders';
import { z } from 'astro/zod';

const book = defineCollection({
  loader: glob({
    pattern: '**/*.md',
    base: './src/content/book',
    generateId: ({ entry }) => entry.replace(/\.md$/, ''),
  }),
  schema: z.object({
    lang: z.enum(['zh-cn', 'en']),
    chapterSlug: z.string(),
    chapter: z.number().int().min(0),
    part: z.enum(['start', 'part-1', 'part-2', 'part-3', 'part-4']),
    title: z.string(),
    subtitle: z.string(),
    description: z.string(),
    readingMinutes: z.number().int().min(1),
    tags: z.array(z.string()).default([]),
    screenshots: z.array(z.string()).default([]),
    walkthrough: z.enum(['first-agent', 'team-sprint', 'resource-pool']).optional(),
    diagram: z.enum(['architecture', 'multi-agent-rooms', 'permission-layers']).optional(),
  }),
});

export const collections = { book };
