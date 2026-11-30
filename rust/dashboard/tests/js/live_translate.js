check('bundled content is at the exact local Windows document URL', location.href === 'https://sig4a-bundled.localhost/dashboard.html');
toolTab('live');
check('real Tool Box Live page is shown', $('tool-live').classList.contains('on'));
check('reading panes precede collapsed source and setup controls',
 !$('live-settings').open && $('live-settings').contains($('live-source')) &&
 $('live-readout').compareDocumentPosition($('live-vi')) & Node.DOCUMENT_POSITION_FOLLOWING &&
 $('live-vi').compareDocumentPosition($('live-settings')) & Node.DOCUMENT_POSITION_FOLLOWING);
$('live-settings').open=true;
const liveRow=(pane,seq)=>$(pane).querySelector('[data-seq="'+seq+'"] .live-line-text');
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
$('live-settings').open=true;
tick($('live-translate'), true);
check('Vietnamese warning is shown without starting capture', !$('live-vi-warning').hidden && $('live-lamp').dataset.listening==='false');
tick($('live-translate'), false);
$('live-refresh').click();
check('refresh enumerates but does not start', await waitFor(() => $('live-device').options.length===2, 3000) && $('live-lamp').dataset.listening === 'false');
setv('live-source', 'mic', 'change');
check('mic requires specific device', $('live-start').disabled);
setv('live-device', 'mic', 'change');
$('live-start').click();
check('start requires helper ack before listening', await waitFor(() => $('live-lamp').dataset.listening === 'true', 2500));
check('English renders as literal text, not HTML', await waitFor(() => Array.from($('live-readout').querySelectorAll('.live-line-text')).some(el=>el.textContent==='<b>fixture English</b>'), 2500) && !$('live-readout').querySelector('b'));
check('unexpected Vietnamese stays suppressed by default', $('live-vi').childElementCount===0);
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
check('resume requires explicit click and drops old session', await waitFor(() => liveRow('live-readout',2)?.textContent === 'newer fixture English', 2500));
check('both English rows remain and delayed VI attaches to the exact first row',
 await waitFor(() => liveRow('live-vi',1)?.textContent === 'delayed fixture VI', 2500) &&
 liveRow('live-readout',1)?.textContent === '<b>fixture English</b>' &&
 liveRow('live-readout',2)?.textContent === 'newer fixture English' &&
 ['Đang chờ dịch','Đã bỏ qua: bản dịch quá dài'].includes(liveRow('live-vi',2)?.textContent));
check('only a truncated VI row gets skipped; the following row still translates',
 await waitFor(() => liveRow('live-vi',2)?.textContent === 'Đã bỏ qua: bản dịch quá dài' &&
 liveRow('live-vi',3)?.textContent === 'following VI', 3000) &&
 liveRow('live-readout',2)?.textContent === 'newer fixture English' &&
 liveRow('live-readout',3)?.textContent === 'following English');
check('evicted and empty rows show exact terminal labels while later translation continues',
 await waitFor(() => liveRow('live-vi',4)?.textContent === 'Hàng đợi đầy' &&
  liveRow('live-vi',5)?.textContent === 'Không có bản dịch' &&
  liveRow('live-vi',6)?.textContent === 'later VI', 3000) &&
 liveRow('live-readout',4)?.textContent === 'evicted English' &&
 liveRow('live-readout',5)?.textContent === 'empty English' &&
 liveRow('live-readout',6)?.textContent === 'later English');
check('translation failure preserves prior VI and keeps English listening live',
 await waitFor(() => $('live-status').textContent.includes('Không có bản dịch thử nghiệm') &&
  liveRow('live-readout',7)?.textContent === 'after disconnect English', 3000) &&
 liveRow('live-vi',6)?.textContent === 'later VI' &&
 $('live-lamp').dataset.listening === 'true');
toolTab('usage');
await sleep(400);
toolTab('live');
check('leaving clears both panes and returning does not reopen', await waitFor(() => $('live-lamp').textContent === 'Chưa nghe' && $('live-readout').textContent === '' && $('live-vi').textContent === '', 2500));
$('live-settings').open=true;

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
