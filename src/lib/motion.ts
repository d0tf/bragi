import gsap from 'gsap';
import { useGSAP } from '@gsap/react';

// Register GSAP React plugin once at module level (gsap-react guideline)
gsap.registerPlugin(useGSAP);

export function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

export { gsap, useGSAP };
