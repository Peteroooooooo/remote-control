// Entry of the Remote Control frontend: built into ../ui/plugin.js with npm run build in web/.
// vue and element-plus come from window.RobotConsole at run time.
import Page from './Page.vue'
import { messages } from './messages'

window.RobotConsole.register({
  id: 'remote_control',
  messages,
  pages: [{ path: 'main', title: { zh: '远程控制', en: 'Remote control' }, component: Page }],
})
