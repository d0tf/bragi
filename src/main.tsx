import 'retouche-dev/instrument';
import '@fontsource-variable/geist';
import '@fontsource-variable/geist-mono';
import './index.css';

import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { Retouche } from 'retouche-dev';
import retoucheConfig from '../retouche.config';
import App from './App';

const enableRetouche = import.meta.env.DEV && import.meta.env.VITE_RETOUCHE === '1';

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
    {enableRetouche && <Retouche config={retoucheConfig} />}
  </StrictMode>,
);
