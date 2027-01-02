"""Run after npm run build. Uses local Chrome and a synthetic release, never downloads a package."""
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import re
from threading import Thread

from playwright.sync_api import expect, sync_playwright

DIST = Path(__file__).resolve().parents[1] / 'dist'
BASE = 'https://github.com/Peteroooooooo/remote-control/releases/download/v0.0.1/'
NAMES = ['remote-control.exe', 'remote-control.apk'] + [
    f'remote-control-{kind}_0.0.1_{arch}{suffix}'
    for arch in ('amd64', 'arm64')
    for kind, suffix in [('desktop', '.deb'), ('desktop', '-legacy.deb'), ('headless', '.tar.gz')]
]
RELEASE = {'tag_name': 'v0.0.1', 'assets': [
    {'name': name, 'browser_download_url': BASE + name, 'size': 1048576} for name in NAMES
]}


class SilentHandler(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def check(browser, origin, width, height, locale, theme):
    page = browser.new_page(viewport={'width': width, 'height': height}, locale=locale,
                            color_scheme=theme, reduced_motion='reduce', accept_downloads=False)
    page.set_default_timeout(5000)
    errors = []
    page.on('pageerror', lambda exc: errors.append(str(exc)))
    page.on('response', lambda res: errors.append(res.url) if res.status >= 400 else None)

    def local_only(route):
        url = route.request.url
        if url.startswith(origin):
            return route.continue_()
        if url.startswith('https://api.github.com/'):
            return route.fulfill(json=RELEASE if url.endswith('/releases/latest') else {'stargazers_count': 123456})
        errors.append(url)
        route.abort()

    page.route('**/*', local_only)
    page.add_init_script("""Object.defineProperty(navigator, 'clipboard', {value: {
        async writeText(value) { if (!window.allowed) throw Error('denied'); window.copied = value }
    }})""")
    page.goto(origin, wait_until='networkidle')
    find = page.locator
    assert find('.site-nav').evaluate('e=>e.scrollWidth<=e.clientWidth+1')
    if width < 916:
        menu = find('.mobile-menu-button')
        menu.click()
        page.keyboard.press('Tab')
        expect(find('.mobile-nav a').first).to_be_focused()
        page.keyboard.press('Escape')
        expect(menu).to_be_focused()

    for area in ['.hero', '.mobile-story']:
        trigger = find(area + ' .zoom-button')
        trigger.click()
        image = find('.zoom-image')
        image.click()
        expect(image).to_have_attribute('aria-pressed', 'true')
        find('.zoom-tools button').first.click()
        expect(image).to_have_attribute('aria-pressed', 'false')
        page.keyboard.press('Escape')
        expect(trigger).to_be_focused()

    expect(find('.hub-target')).to_have_count(7)
    find('.hub-target').last.click()
    expect(find('.hub-back')).to_be_focused()
    page.keyboard.press('Escape')
    expect(find('.hub-target').last).to_be_focused()
    for index in (1, 2):
        find('.mobile-tabs button').nth(index).click()
        surface = find('.touch-surface')
        surface.press('ArrowRight')
        surface.press('Enter')
        expect(find('.touch-folder[data-picked=true]')).to_have_count(1)
        surface.press('Escape')
        expect(find('.touch-folder[data-picked=true]')).to_have_count(0)

    # Scroll across the chapter and change themes without losing the selected step.
    board = find('.agent-scenario-board')
    board.evaluate("e=>e.scrollIntoView({block:'center',behavior:'instant'})")
    find('.agent-step-tabs button').nth(2).click()
    for mode in (theme, 'light' if theme == 'dark' else 'dark', theme):
        if find('html').get_attribute('data-theme') != mode:
            page.get_by_role('button', name='Toggle theme').click()
        expect(find('html')).to_have_attribute('data-theme', mode)
        expect(board).to_have_attribute('data-step', '1')
        assert page.evaluate("""() => {
            const style = selector => getComputedStyle(document.querySelector(selector))
            return ['.site-nav', '#agent-scenario-title', '#developer-title'].every(
                s => style(s).color === style('body').color
            ) && style('.agent-chapter').backgroundColor === 'rgba(0, 0, 0, 0)'
              && style('.developer-window').colorScheme === style('body').colorScheme
        }""")
    station = find('.agent-station').first
    station.press('Enter')
    expect(find('.agent-node-tooltip')).to_be_visible()
    station.press('Escape')
    expect(find('.agent-node-tooltip')).to_have_count(0)
    find('.skill-guide-trigger').click()
    find('.guide-plugins').click()
    find('.guide-install').click()
    expect(find('.guide-ready')).to_be_visible()
    assert find('.guide-sheet').evaluate('e=>getComputedStyle(e).color===getComputedStyle(document.body).color')
    find('.guide-start').click()
    expect(find('.agent-scenario-board')).to_have_attribute('data-step', '1')

    tabs = find('.cli-tabs button')
    tabs.first.press('ArrowRight')
    expect(tabs.nth(1)).to_have_attribute('aria-selected', 'true')
    commands = '\n'.join(find('#cli-example p > span').all_text_contents())
    assert commands
    for button, text in [(find('.cli-copy-btn'), commands),
                         (find('[data-platform=android] .copy-link-btn'), BASE + 'remote-control.apk')]:
        page.evaluate('window.allowed=false')
        button.click()
        expect(find('.manual-copy textarea')).to_have_value(text)
        page.keyboard.press('Escape')
        expect(button).to_be_focused()
        page.evaluate('window.allowed=true')
        button.click()
        expect(button).to_have_class(re.compile(r'\bis-copied\b'))
        assert page.evaluate('window.copied') == text

    find('.route-hop').last.click()
    expect(find('.route-map')).to_have_attribute('data-route', 'relay')
    expect(find('.route-pulse')).to_have_count(0)
    find('.pc-range').press('End')
    expect(find('.pc-range')).to_have_value('96')
    find('.pc-reset').click()
    expect(find('.pc-range')).to_have_value('50')
    for i, src in enumerate(['/assets/fleet-deploy-settings.png', '/assets/relay-illustration.svg']):
        find('.ops-item button').nth(i).press('Enter')
        preview = find('.ops-window.is-front img')
        expect(preview).to_have_attribute('src', src)
        preview.hover()
        expect(find('.ops-stack :is(.screenshot-lens, .lens-glass, .zoom-button)')).to_have_count(0)

    linux = find('[data-platform=linux] .pkg-link')
    linux.click()
    expect(find('.install-files a')).to_have_count(6)
    find('.install-help-toggle').click()
    expect(find('.install-help-toggle')).to_have_attribute('aria-expanded', 'true')
    page.keyboard.press('Escape')
    expect(linux).to_be_focused()
    find('.faq-trigger').first.press('End')
    expect(find('.faq-trigger').last).to_be_focused()
    page.keyboard.press('Enter')
    expect(find('.faq-trigger').last).to_have_attribute('aria-expanded', 'true')

    if width >= 916:
        find('.clarity-screen .screenshot-lens').hover()
        expect(find('.clarity-screen .lens-glass')).to_be_visible()
        page.emulate_media(reduced_motion='no-preference')
        track = find('.clarity-track')
        track.evaluate("e=>e.scrollIntoView({behavior:'instant'})")
        expect(find('.clarity-display')).to_have_attribute('data-sharp', 'false')
        track.evaluate("e=>scrollBy({top:e.getBoundingClientRect().bottom-innerHeight,behavior:'instant'})")
        expect(find('.clarity-display')).to_have_attribute('data-sharp', 'true')
        find('.clarity-screen .screenshot-lens').hover()
        expect(find('.clarity-screen .lens-glass')).to_be_visible()
        page.emulate_media(reduced_motion='reduce')
        expect(find('.clarity-screen canvas')).to_be_hidden()

    assert not errors, errors
    page.close()
    print('PASS', width, locale, theme)


if __name__ == '__main__':
    if not (DIST / 'index.html').exists():
        raise SystemExit('Run npm run build first.')
    with ThreadingHTTPServer(('127.0.0.1', 0), partial(SilentHandler, directory=DIST)) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        try:
            with sync_playwright() as pw:
                chrome = pw.chromium.launch(channel='chrome')
                for settings in [(1366, 900, 'zh-CN', 'light'), (390, 844, 'zh-CN', 'light'), (320, 720, 'en-US', 'dark')]:
                    check(chrome, f'http://127.0.0.1:{server.server_port}/', *settings)
                chrome.close()
        finally:
            server.shutdown()
