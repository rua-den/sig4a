check('bundled content is at the exact local Windows document URL', location.href === 'https://sig4a-bundled.localhost/dashboard.html');
toolTab('live');
check('real Tool Box Live page is shown', $('tool-live').classList.contains('on'));
check('Live primary controls keep source and translation context together', $('live-source').compareDocumentPosition($('live-start'))&Node.DOCUMENT_POSITION_FOLLOWING && $('live-vi').compareDocumentPosition($('live-readout'))&Node.DOCUMENT_POSITION_FOLLOWING);
check('Vietnamese translation is selected by default', $('live-translate').checked && !$('live-start').disabled);
check('opening does not listen', $('live-lamp').dataset.listening === 'false');
$('live-check-start').click();
check('audio check without the helper asks for the full ZIP, not microphone permissions',
 await waitFor(() => !$('live-check-result').hidden &&
 $('live-check-status').textContent.includes('Thiếu bộ chạy Live Translate') &&
 $('live-check-status').textContent.includes('ZIP đầy đủ') && !$('live-check-start').disabled,3000) &&
 !$('live-check-status').textContent.includes('quyền') && $('live-lamp').dataset.listening==='false');
$('live-refresh').click();
check('missing helper gives actionable setup message', await waitFor(() => $('live-status').textContent.includes('Chưa cài helper'), 3000));
check('no listening indicator after missing helper', $('live-lamp').dataset.listening === 'false');
toolTab('overview');
await stage('install');

toolTab('live');
await sleep(400);
await stage('opened');
tick($('live-translate'), true);
check('Vietnamese warning is shown', !$('live-vi-warning').hidden);
let result = await api.live_start({source:'playback',device_id:null,translate:true,consent:true},liveNonce);
check('native guard rejects absent consent independently', result.code === 'consent_required' && result.phase === 'idle');
tick($('live-translate'), false);
$('live-refresh').click();
check('refresh enumerates but does not start', await waitFor(() => $('live-device').options.length===2, 3000) && $('live-lamp').dataset.listening === 'false');
setv('live-source', 'mic', 'change');
check('mic requires specific device', $('live-start').disabled);
setv('live-device', 'mic', 'change');
$('live-start').click();
check('start requires helper ack before listening', await waitFor(() => $('live-lamp').dataset.listening === 'true', 2500));
check('English renders as literal text, not HTML', await waitFor(() => $('live-readout').textContent === '<b>fixture English</b>', 2500) && !$('live-readout').firstElementChild);
check('unexpected Vietnamese stays suppressed by default', $('live-vi').hidden);
await api.live_start({source:'mic',device_id:'mic',translate:false,consent:false},liveNonce);
$('live-pause').click();
check('pause clears immediately and waits for disposed ACK', await waitFor(() => $('live-start').textContent === 'Tiếp tục', 2500) && $('live-readout').textContent === '');
const pausedCheck = await api.live_check_start({source:'playback',device_id:null},liveNonce);
check('audio check cannot replace paused regular Resume', $('live-check-start').disabled &&
 pausedCheck.phase==='paused' && !pausedCheck.checking && pausedCheck.check===null && $('live-start').textContent==='Tiếp tục');
await sleep(300);
check('in-flight captions cannot refill paused view', $('live-readout').textContent === '' && $('live-lamp').dataset.listening === 'false');
tick($('live-translate'), true);
tick($('live-consent'), true);
$('live-start').click();
check('resume requires explicit click and drops old session', await waitFor(() => $('live-readout').textContent === 'newer fixture English', 2500));
check('delayed VI keeps its exact source after newer EN', await waitFor(() => $('live-vi').textContent === 'VI · <b>fixture English</b> → delayed fixture VI', 2500) && $('live-readout').textContent === 'newer fixture English');
toolTab('usage');
await sleep(400);
toolTab('live');
check('leaving clears content/capture and returning does not reopen', await waitFor(() => $('live-lamp').textContent === 'Chưa nghe' && $('live-readout').textContent === '', 2500));

$('live-english-only').click();
setv('live-device','hang','change');
$('live-start').click();
check('hang fixture entered listening', await waitFor(() => $('live-lamp').dataset.listening==='true',2500));
await stage('before-timeout');
$('live-stop').click();
check('no stop ACK fails closed with actionable timeout', await waitFor(() => $('live-status').textContent.includes('không phản hồi kịp'),5000));
check('timeout never returns captions/listening', $('live-lamp').dataset.listening==='false' && $('live-readout').textContent==='');
await stage('after-timeout');

setv('live-device','mic','change');
$('live-start').click();
check('explicit restart reopens after the failed helper is gone', await waitFor(() => $('live-lamp').dataset.listening==='true',2500));
await stage('before-lease-loss');
clearInterval(liveHeartbeatLoop);
// Fire and forget: the fixture deliberately stalls native event dispatch longer
// than the lease, while the test process watches the exact helper handle.
window.__cu_send('__e2e_suspend_tao');
check('expired view lease fails closed and clears visible cues', await waitFor(() => $('live-status').textContent.includes('Không còn thấy cửa sổ phụ đề'), 8500) && $('live-readout').textContent === '' && $('live-lamp').dataset.listening === 'false');
liveHeartbeatLoop=setInterval(sendLiveHeartbeat,600);
sendLiveHeartbeat();
await sleep(350);
check('restored heartbeat does not automatically reopen audio', $('live-lamp').dataset.listening === 'false');
$('live-start').click();
check('explicit restart required after heartbeat loss', await waitFor(() => $('live-lamp').dataset.listening==='true',2500));
location.assign('https://sig4a.invalid/must-not-navigate');
check('foreign navigation is blocked and shuts down the active session', await waitFor(() => $('live-status').textContent.includes('Không còn thấy cửa sổ phụ đề'), 4000) && location.href === 'https://sig4a-bundled.localhost/dashboard.html');
sendLiveHeartbeat();
await sleep(350);
$('live-start').click();
check('restart after denied navigation is explicit', await waitFor(() => $('live-lamp').dataset.listening==='true',2500));
await stage('before-hard-kill');
return {R};
