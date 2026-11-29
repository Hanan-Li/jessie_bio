"use client";

import { createContext, useContext, useState, type ReactNode } from "react";
import { useStore } from "zustand";

import type { SpecIndex } from "@/lib/builder/connect";
import {
  createBuilderStore,
  type BuilderState,
  type BuilderStore,
  type Draft,
} from "@/lib/builder/store";

/**
 * React context hands the page's store and the spec index to every builder
 * component, however deep, without passing them through each layer as
 * props.
 */
const StoreContext = createContext<BuilderStore | null>(null);
const SpecsContext = createContext<SpecIndex | null>(null);

export function BuilderProvider({
  initial,
  specs,
  children,
}: {
  initial: Draft;
  specs: SpecIndex;
  children: ReactNode;
}) {
  // Created once for this page: later renders keep the same store.
  const [store] = useState(() => createBuilderStore(initial));
  return (
    <StoreContext.Provider value={store}>
      <SpecsContext.Provider value={specs}>{children}</SpecsContext.Provider>
    </StoreContext.Provider>
  );
}

export function useBuilderStore(): BuilderStore {
  const store = useContext(StoreContext);
  if (!store) throw new Error("useBuilderStore must be used inside BuilderProvider");
  return store;
}

/**
 * Read one slice of the builder's state: `useBuilder((s) => s.canvas)`.
 * The component re-renders only when that slice changes.
 */
export function useBuilder<T>(selector: (state: BuilderState) => T): T {
  return useStore(useBuilderStore(), selector);
}

export function useSpecs(): SpecIndex {
  const specs = useContext(SpecsContext);
  if (!specs) throw new Error("useSpecs must be used inside BuilderProvider");
  return specs;
}
