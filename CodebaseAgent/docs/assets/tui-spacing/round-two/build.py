"""Design-only cell transformations. Run after exporting current production fixtures."""
import copy
import html
import json
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent
CASES = [
    ("answer-zh-Hans-wide", "01 普通问答", "去掉角色标题与正文之间的空行；消息之间、Markdown段落和代码块留白保留。", "message"),
    ("answer-zh-Hans-narrow", "02 窄屏问答", "当前视口已滚到回答正文，角色标题在屏幕外，因此本图保持原样。实际实现需验证重排后的阅读锚点，不用裁剪图模拟新增内容。", "keep"),
    ("running-queue", "03 运行中的过程区", "用户消息内部少一行；过程标题保持左对齐，状态文字缩进到工具列表的起始列，表达它属于同一过程组。", "process"),
    ("running-queue-narrow", "04 窄屏过程区", "采用相同分组规则；待发、模型、输入与快捷提示全部保留。", "process"),
    ("language-popup", "05 语言弹窗", "高度由内容决定：保留当前语言与来源，信息与选项间留一行，选项与操作间留一行；内容距边框增加两列。", "popup"),
    ("language-popup-narrow", "06 窄屏弹窗", "窄屏同样保留信息、四个选项与简短操作提示；不把宽屏完整快捷提示硬塞进来。", "popup"),
    ("multiline-wide", "07 多行输入", "建议保持现状：正文编辑、反馈、行数提示已有独立空间；本轮不继续压缩输入卡片。", "keep"),
    ("multiline", "08 低窗口多行输入", "建议保持现状：行数提示与底部快捷提示之间保留间隔，避免内容拥挤。", "keep"),
]


def blank(cell):
    return dict(cell, text=" ", bold=False)


def meaningful(rows):
    return [c["text"] for row in rows for c in row if c["text"].strip() and c["text"] != "│"]


def proposal(data, mode):
    w, h = data["width"], data["height"]
    rows = [copy.deepcopy(data["cells"][y*w:(y+1)*w]) for y in range(h)]
    original = copy.deepcopy(rows)
    if mode in ("message", "process"):
        end = data["body"]["y"] + data["body"]["height"]
        remove = [3, 7] if mode == "message" else [3]
        for y in remove:
            assert all(not c["text"].strip() or c["text"] == "│" for c in rows[y])
        body = [row for y, row in enumerate(rows[:end]) if y not in remove]
        body += [[blank(c) for c in rows[end-1]] for _ in remove]
        rows[:end] = body
        if mode == "process":
            matches = [y for y, row in enumerate(rows[:end]) if "正在思考中" in "".join(c["text"].strip() for c in row)]
            assert len(matches) == 1
            y = matches[0]
            assert all(not c["text"].strip() for c in rows[y][-2:])
            rows[y] = [blank(rows[y][0]), blank(rows[y][1])] + rows[y][:-2]
        assert meaningful(rows) == meaningful(original), "Content lost or reordered"
        assert rows[end:] == original[end:], "Composer changed"
    elif mode == "popup":
        top = next(y for y, row in enumerate(rows) if any(c["text"] == "┌" for c in row))
        bottom = next(y for y in range(top+1, h) if any(c["text"] == "└" for c in rows[y]))
        left = next(x for x,c in enumerate(rows[top]) if c["text"] == "┌")
        right = max(x for x,c in enumerate(rows[top]) if c["text"] == "┐")
        # Header + two metadata rows + gap + four options + gap + help + border.
        selected = [top, top+1, top+2, None, *range(top+3, top+7), None, bottom-1, bottom]
        new_top = (h-len(selected))//2
        for y in range(top,bottom+1):
            for x in range(left,right+1):
                rows[y][x] = blank(original[top-1][x])
        for offset, source in enumerate(selected):
            row = copy.deepcopy(original[source if source is not None else top+7][left:right+1])
            if source is None:
                assert all(not c["text"].strip() for c in row[1:-1])
            elif source not in (top,bottom):
                assert all(not c["text"].strip() for c in row[-3:-1])
                row = row[:1] + [blank(row[1]),blank(row[1])] + row[1:-3] + row[-1:]
            rows[new_top+offset][left:right+1] = row
        def panel_text(grid, start, end):
            return [c["text"] for row in grid[start:end] for c in row[left+1:right]
                    if c["text"].strip()]
        assert panel_text(original,top+1,bottom) == panel_text(rows,new_top+1,new_top+len(selected)-1)
    return rows


def svg(rows):
    w,h = len(rows[0]),len(rows)
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" width="{w*10}" height="{h*20}" viewBox="0 0 {w*10} {h*20}">']
    for y,row in enumerate(rows):
        for x,c in enumerate(row):
            out.append(f'<rect x="{x*10}" y="{y*20}" width="10" height="20" fill="rgb{tuple(c["bg"])}"/>')
    for y,row in enumerate(rows):
        for x,c in enumerate(row):
            text=c['text']
            if not text.strip(): continue
            cols=sum(0 if unicodedata.combining(ch) else 2 if unicodedata.east_asian_width(ch) in ('W','F') else 1 for ch in text)
            weight=' font-weight="bold"' if c['bold'] else ''
            out.append(f'<text x="{x*10}" y="{y*20+16}" fill="rgb{tuple(c["fg"])}" font-family="Consolas,Microsoft YaHei,monospace" font-size="16" textLength="{max(cols,1)*10}" lengthAdjust="spacingAndGlyphs"{weight}>{html.escape(text)}</text>')
    return ''.join(out)+'</svg>'


page = ['''<!doctype html><html lang="zh-CN"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>TUI · 第二轮视觉对照</title><style>
*{box-sizing:border-box}body{margin:0;background:#15181d;color:#e7edf3;font:16px/1.75 system-ui,sans-serif}main{max-width:2160px;margin:auto;padding:32px}header{max-width:1080px}h1{font-size:32px;line-height:1.3}h2{font-size:23px;margin:0}h3{font-size:14px;color:#90d8cf;margin:10px 0}p{color:#b9c4cf}a{color:#90d8cf}nav{display:flex;flex-wrap:wrap;gap:8px;margin:24px 0}nav a{padding:5px 12px;background:#252c35;border-radius:5px;text-decoration:none}.note{border-left:3px solid #90d8cf;padding:4px 20px;background:#1c232b}section{padding:28px 0;border-top:1px solid #35404b;scroll-margin-top:16px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:20px}.panel{min-width:0;overflow:auto}img{display:block;border:1px solid #35404b;max-width:100%;height:auto}body.actual img{max-width:none}.caption{max-width:1100px}.tag{font-size:13px;color:#90d8cf}label{display:block;margin:20px 0}footer{max-width:1100px;padding:24px 0}@media(max-width:900px){main{padding:18px}.pair{grid-template-columns:1fr}h1{font-size:27px}}
</style><main><header><span class="tag">CodebaseAgent / 第二轮 / 待确认设计</span><h1>减少组内空白，让层级靠对齐表达</h1>
<p>本页保留已确认的设计对照：左侧是修改前真实 Ratatui 渲染（合成公开数据），右侧是同一字符网格上的设计示意。三处调整已实现，查看<a href="implemented/index.html">交付后的真实渲染</a>。</p>
<div class="note"><p>看三个问题：标题与正文是否太贴？过程状态是否更像同一组？弹窗收紧后是否仍从容清楚？多行输入作为保留项一起展示。</p><p>文字仍按整数行列排版，浏览器字体不等同实际终端。宽屏图默认缩放以便并排；需要判断字距时切到原尺寸。窄屏问答保留真实滚动位置，不编造屏幕外内容。</p></div>
<label><input id="actual" type="checkbox"> 按原尺寸显示（10 × 20 像素对应一格；超宽时横向滚动）</label></header><nav>''']
for i,(_,label,_,_) in enumerate(CASES):
    page.append(f'<a href="#case-{i}">{label}</a>')
page.append('</nav>')
for i,(name,label,note,mode) in enumerate(CASES):
    data=json.loads((ROOT/'current'/f'{name}.json').read_text(encoding='utf-8'))
    w=data['width']
    original=[data['cells'][y*w:(y+1)*w] for y in range(data['height'])]
    for suffix,rows in [('current',original),('proposed',proposal(data,mode))]:
        (ROOT/f'{name}-{suffix}.svg').write_text(svg(rows),encoding='utf-8')
    page.append(f'<section id="case-{i}"><h2>{label} · {w}列 × {data["height"]}行</h2><p class="caption">{note}</p><div class="pair">')
    for suffix,title in [('current','当前 · 真实渲染'),('proposed','建议 · 设计示意' if mode!='keep' else '建议保留 · 与左侧相同')]:
        page.append(f'<div class="panel"><h3>{title}</h3><img src="{name}-{suffix}.svg" alt="{label}：{title}"></div>')
    page.append('</div></section>')
page.append('''<footer><h2>确认后的实现边界</h2><p>消息仅调整角色标题到正文的间隔，段落与消息边界保留；过程状态只改对齐，不改状态事实。弹窗按实际内容计算高度，有错误时扩展或滚动保留反馈；三语、极低窗口与选项命中需在实现时验证，不把当前无错误示意当成完整验收。输入、待发和底部帮助沿用上一轮已确认布局。</p><p><a href="current/index.html">查看全部14组真实渲染</a> · <a href="README.md">来源与制作说明</a></p></footer><script>document.querySelector('#actual').addEventListener('change',e=>document.body.classList.toggle('actual',e.target.checked));</script></main></html>''')
(ROOT/'index.html').write_text('\n'.join(page),encoding='utf-8')
print('Built 8 comparisons; content preservation and unchanged composer assertions passed.')
