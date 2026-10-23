"""Build a design-only comparison from captured production cells (no runtime changes)."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent
CASES = ["answer-zh-Hans-wide", "running-queue", "error", "multiline"]
LABELS = ["正常问答", "运行与待发", "窄屏错误提示", "低屏多行输入"]
page = ['''<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>间距优化 · 第一轮对照</title>
<style>body{margin:32px;background:#17191c;color:#e5e7eb;font:16px/1.7 system-ui,sans-serif}main{max-width:1500px;margin:auto}h1{font-size:28px}h2{margin-top:40px}p{max-width:1000px;color:#bfc7d1}.pair{display:grid;grid-template-columns:1fr 1fr;gap:24px}.panel{min-width:0;overflow:auto}img{display:block;width:100%;max-width:1000px;border:1px solid #424a54}.narrow img{width:400px;max-width:100%}h3{font-size:16px;color:#94d9cf}a{color:#9bc7ef}strong{color:#fff}@media(max-width:850px){.pair{grid-template-columns:1fr}body{margin:16px}}label{display:block;margin:20px 0}.notes{border-left:3px solid #94d9cf;padding-left:20px}</style>
<main><h1>先把底部两段空白合成一段</h1>
<p>本页保留已获确认的设计对照：左侧是修改前程序的真实 Ratatui 渲染缓冲区，右侧是按同一字符网格制作的<strong>设计示意</strong>。交付后的真实渲染见<a href="implemented/index.html">实现样例</a>。字体由浏览器绘制，不代替实际终端验收。</p>
<div class="notes"><p>推荐第一步：保留输入框内部上下各一行留白，取消快捷提示上方额外的一行空白。输入框与快捷提示之间由两行空白变为一行，多出来的一行还给正文。</p>
<p>输入文字、错误提示、待发内容和模型信息全部保留。输入框底边若正在显示行数，则保留原间隔，避免行数与快捷提示紧贴。文字仍按整行移动；没有半行排版。窗口低于16行、弹窗和消息内部间距本轮示意均不调整。</p></div>
<label><input id="crop" type="checkbox" checked> 只看底部操作区域（取消后看完整画面）</label>
''']

for name, label in zip(CASES, LABELS):
    data = json.loads((ROOT / f"{name}.json").read_text(encoding="utf-8"))
    width, height = data["width"], data["height"]
    dock_start = data["body"]["y"] + data["body"]["height"]
    help_start = height - data["help_rows"]
    assert data["help_rows"] == 3
    assert all(not c["text"].strip() for c in data["cells"][help_start*width:(help_start+1)*width])
    bottom = data["input"]["y"] + data["input"]["height"] - 1
    can_merge = all(not c["text"].strip() for c in data["cells"][bottom*width:(bottom+1)*width])
    source = (ROOT / f"{name}.svg").read_text(encoding="utf-8")

    def shift(match):
        element = match.group(0)
        y = re.search(r' y="(\d+)"', element)
        if not y:
            return element
        old = int(y.group(1))
        row = old // 20
        if row == help_start:
            return ""
        if dock_start <= row < help_start:
            return element[:y.start(1)] + str(old + 20) + element[y.end(1):]
        return element

    candidate = re.sub(r'<rect\b[^>]*/>|<text\b[^>]*>.*?</text>', shift, source)
    background = data["cells"][(dock_start-1)*width]["bg"]
    candidate = candidate.replace('</svg>', f'<rect x="0" y="{dock_start*20}" width="{width*10}" height="20" fill="rgb({background[0]},{background[1]},{background[2]})"/></svg>')
    if not can_merge:
        candidate = source
    (ROOT / f"{name}-proposed.svg").write_text(candidate, encoding="utf-8")
    # Separate cropped files make the same grid comparison usable offline.
    top = max(0, dock_start - 2) * 20
    for suffix, svg in [("", source), ("-proposed", candidate)]:
        cropped = re.sub(r'height="\d+" viewBox="0 0 \d+ \d+"', f'height="{height*20-top}" viewBox="0 {top} {width*10} {height*20-top}"', svg, count=1)
        (ROOT / f"{name}{suffix}-dock.svg").write_text(cropped, encoding="utf-8")
    page.append(f'<section><h2>{label} · {width}列 × {height}行</h2><div class="pair {"narrow" if width < 80 else ""}">')
    for suffix, title in [("", "修改前 · 生产渲染"), ("-proposed", "已确认方案 · 设计示意")]:
        page.append(f'<div class="panel"><h3>{title}</h3><img data-base="{name}{suffix}" src="{name}{suffix}-dock.svg" alt="{label}：{title}"></div>')
    page.append('</div></section>')
    if not can_merge:
        page.append('<p>此场景输入框底边显示行数：推荐保留现有间隔，因此左右相同。压缩以实际空白为条件，不按窗口高度机械统一。</p>')

page.append('''<h2>这一轮先对齐什么</h2><p>看输入区与快捷提示之间的一行间隔是否更自然，以及错误和多行输入是否仍有足够呼吸空间。消息分组、弹窗等先看<a href="index.html">完整现状样例</a>，有明确问题再给针对性方案，不为统一外观机械缩小所有留白。</p>
<script>document.querySelector('#crop').onchange=e=>{document.querySelectorAll('img[data-base]').forEach(img=>img.src=img.dataset.base+(e.target.checked?'-dock':'')+'.svg')};</script></main></html>''')
(ROOT / "comparison.html").write_text("\n".join(page), encoding="utf-8")
print("Built 4 design comparisons; occupied input bottom rows retain their gap; removed rows verified blank.")
