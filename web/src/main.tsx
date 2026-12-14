import { Router } from '@solidjs/router';
import { render } from 'solid-js/web';
import { App, routes } from './App';
import './lib/theme';
import './style.css';

render(() => <Router root={App}>{routes}</Router>, document.getElementById('app')!);
