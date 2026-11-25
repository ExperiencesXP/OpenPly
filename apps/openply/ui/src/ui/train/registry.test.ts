import { describe, expect, it } from 'vitest';
import { registerTrainSection, trainSections } from './registry';

describe('Train section registry', () => {
  it('keeps sections in registration order and exposes their mount contract', () => {
    const mount = () => () => undefined;
    registerTrainSection({ id: 'registry-test-a', label: 'A', icon: '<svg></svg>', mount });
    registerTrainSection({ id: 'registry-test-b', label: 'B', icon: '<svg></svg>', mount });

    const registered = trainSections.filter((section) => section.id.startsWith('registry-test-'));
    expect(registered.map((section) => section.id)).toEqual(['registry-test-a', 'registry-test-b']);
    expect(registered[0]?.mount).toBe(mount);
  });
});
