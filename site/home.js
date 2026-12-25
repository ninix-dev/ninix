const get = document.querySelector('#get');
function selectFormat() {
  const mode = document.querySelector('.choices :checked').value;
  get.href = get.dataset[mode];
  get.querySelector('b').textContent = mode === 'setup' ? '下载安装版' : '下载便携版';
  get.querySelector('small').textContent = mode === 'setup' ? get.dataset.sizeSetup : get.dataset.sizePortable;
}
document.querySelector('.choices').addEventListener('change', selectFormat);
window.addEventListener('pageshow', selectFormat);

// 先显示可操作的页面，尺寸标注和光标单独绘制，动画期间也可下载。
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const replay = document.querySelector('#replay');
let running = [];
function draw() {
  if (reduced.matches || running.length) return;
  document.body.classList.add('drawing');
  const colors = ['#7355c6', '#3974da', '#118675', '#bd5075', '#594ecf'];
  document.querySelectorAll('[data-mark]').forEach((el, i) => {
    const frame = document.createElement('div');
    frame.className = 'frame';
    frame.setAttribute('aria-hidden','true');
    frame.style.setProperty('--pen', colors[i]);
    if (getComputedStyle(el).position === 'static') el.style.position = 'relative';
    const dims = document.createElement('span');
    const cursor = document.createElement('i');
    dims.textContent = el.offsetWidth + ' × ' + el.offsetHeight;
    cursor.textContent = el.dataset.mark;
    frame.append(dims, cursor);
    el.appendChild(frame);
    const timer = {duration: 1500, delay: i * 175, easing: 'cubic-bezier(.22,.68,.31,1)', fill: 'both'};
    const path = frame.animate([
      {opacity:0,width:'8%',height:'6%'}, {opacity:1,offset:.1},
      {width:'100%',height:'100%',offset:.5}, {opacity:1,offset:.78},
      {width:'100%',height:'100%',opacity:0}
    ],timer);
    running.push(path);
    if (i === 1 || i === 4) {
      running.push(el.animate([{clipPath:'inset(-40px 100% -40px -40px)'},{clipPath:'inset(-40px -45px -40px -40px)'}],{...timer,duration:740}));
    }
  });
  Promise.allSettled(running.map(a=>a.finished)).then(()=>{
    running.forEach(a=>a.cancel());
    document.querySelectorAll('.frame').forEach(f=>f.remove());
    document.body.classList.remove('drawing');
    running=[];
  });
}
function finish() { running.forEach(a=>a.finish()); }
replay.addEventListener('click', draw);
window.addEventListener('resize',finish);
window.addEventListener('pointerdown',finish);
reduced.addEventListener('change',finish);
if (!location.hash) draw();
