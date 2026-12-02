#!/usr/bin/env python3
"""Writes landing/field-words.bin: the words the home page's stroke field writes, in stroke order from the
app's own handwriting data, so the page carries a few kilobytes rather than the whole sets.

  python3 scripts/site-field-words.py [assets/hanzi]

Latin with its accents comes from assets/glyphs/handwritten.json (Excalifont centerlines), kana from
assets/glyphs/kana.json (KanjiVG), Hangul from assets/glyphs/hangul.json.gz (Xiaolai), and kanji and hanzi from the
folder `alcyo-tools fetch glyphs` writes (hanzi-writer-data), else from assets/glyphs/kanji.json.gz (KanjiVG). A
word with a character none of them has is left out, and one spelled alike in two languages is kept once. Each word is in a language the app hears: English,
Chinese, Japanese and Korean by its own models, and German, French, Spanish and Italian by Apple's recognizer, which
follows the Mac's or iPad's language in Automatic.

The file stores each glyph once and each word as a list of glyphs:
  u16 glyphs; per glyph: u16 advance (milli-em), u8 strokes; per stroke: u8 points, then u8 x, u8 y, each (v + 0.2) / 1.6 of 255
  u16 words;  per word:  u8 language (0 Latin, 1 Japanese, 2 Korean, 3 Chinese), u8 length, u16 glyph each"""
import gzip, json, math, pathlib, struct, sys

REPO = pathlib.Path(__file__).resolve().parent.parent
HANZI = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else REPO / 'assets/hanzi'
OUT = REPO / 'landing/field-words.bin'

WORDS = {
    0: [  # English, German, French, Spanish, Italian: about 45 each
        'plan', 'launch', 'notes', 'budget', 'agenda', 'owner', 'deadline', 'review', 'roadmap', 'draft', 'scope', 'risk',
        'goal', 'next step', 'follow-up', 'decision', 'sprint', 'demo', 'feedback', 'priority', 'milestone', 'summary',
        'action item', 'kickoff', 'retro', 'timeline', 'estimate', 'blocker', 'release', 'design', 'metrics', 'pricing',
        'hiring', 'customer', 'proposal', 'update', 'question', 'sign-off', 'handover', 'target', 'forecast', 'backlog',
        'quarter', 'workshop', 'brainstorm',
        'Termin', 'Lösung', 'Prüfung', 'Größe', 'Besprechung', 'Ziel', 'Entwurf', 'Frist', 'Ergebnis', 'Aufgabe',
        'Übersicht', 'Änderung', 'nächste Schritte', 'Protokoll', 'Kosten', 'Angebot', 'Kunde', 'Zeitplan', 'Freigabe',
        'Rückmeldung', 'Abstimmung', 'Entscheidung', 'Vorschlag', 'Planung', 'Umsatz', 'Qualität', 'Prozess', 'Bericht',
        'Fragen', 'Lieferung', 'Mitarbeiter', 'Schulung', 'Vertrag', 'Prioritäten', 'Abteilung', 'Übergabe', 'Meilenstein',
        'Kennzahlen', 'Risiko', 'Strategie', 'Ausblick', 'Abschluss', 'Zusammenfassung', 'Verantwortung', 'Ideen',
        'réunion', 'décision', 'équipe', 'idée', 'ordre du jour', 'échéance', 'priorité', 'résumé', 'prochaine étape',
        'coût', 'objectif', 'compte rendu', 'à faire', 'présentation', 'projet', 'client', 'calendrier', 'livraison',
        'réponse', 'retour', 'questions', 'proposition', 'rapport', 'stratégie', 'croissance', 'qualité', 'besoin',
        'délai', 'étape', 'validation', 'lancement', 'maquette', 'chiffres', 'contrat', 'embauche', 'formation',
        'prévision', 'synthèse', 'bilan', 'suivi', 'réussite', 'problème', 'solution', 'accord', 'démarrage',
        'reunión', 'mañana', 'año', 'acuerdo', 'tarea', 'decisión', 'próximos pasos', 'presupuesto', 'equipo', 'revisión',
        'calendario', 'resumen', 'lanzamiento', 'objetivo', 'plazo', 'propuesta', 'informe', 'estrategia', 'crecimiento',
        'calidad', 'preguntas', 'entrega', 'diseño', 'precio', 'ventas', 'riesgo', 'meta', 'prioridad', 'avance',
        'solución', 'borrador', 'pendiente', 'seguimiento', 'aprobación', 'fecha', 'mejora', 'resultado', 'encuesta',
        'horario', 'junta', 'éxito', 'opinión', 'cambio', 'gastos', 'cifras',
        'riunione', 'più', 'perché', 'decisione', 'scadenza', 'obiettivo', 'attività', 'prossimi passi', 'verbale',
        'priorità', 'bilancio', 'già', 'progetto', 'cliente', 'squadra', 'proposta', 'rapporto', 'strategia', 'crescita',
        'qualità', 'domande', 'consegna', 'contratto', 'prezzo', 'vendite', 'rischio', 'traguardo', 'avanzamento',
        'soluzione', 'bozza', 'responsabile', 'approvazione', 'data', 'miglioramento', 'risultato', 'sondaggio', 'orario',
        'successo', 'opinione', 'cambiamento', 'lancio', 'riepilogo', 'ordine del giorno', 'fattura', 'città',
    ],
    1: ['会議', '予定', '確認', '資料', 'まとめ', 'メモ', 'タスク', 'けってい', '議事録', '締め切り', '担当', '課題', '次回',
        '目標', '進捗', '予算', '共有', '提案', '打ち合わせ', 'スケジュール', 'レビュー', 'アイデア', '決定', '報告', '優先',
        '検討', '期限', '方針', '結論', '質問', '改善', '整理', '発表', '承認', '企画', '営業', '顧客', '契約', '見積もり',
        '納期', '品質', '開発', '設計', '仕様', '試験', '出張', '会社', '部署', '社員', '上司', '相談', '連絡', '変更', '追加',
        '削除', '修正', '完了', '開始', '終了', '準備', '確定', '来週', '今週', '明日', '午前', '午後', '参加', '欠席', '説明',
        '理由', '結果', '分析', '戦略', '売上', '利益', '費用', '計画書', '会議室', '議題', 'よろしく', 'おつかれさま',
        'ありがとう', 'おねがい', 'ミーティング', 'プロジェクト', 'チーム', 'リリース', 'デザイン', 'テスト', 'データ', 'メール',
        'ゴール', 'リスク', 'フィードバック', 'サポート', 'マネージャー', 'クライアント', 'プレゼン', 'アジェンダ', 'ふりかえり'],
    2: ['회의', '결정', '일정', '계획', '확인', '메모', '담당', '마감', '목표', '예산', '공유', '회의록', '다음 단계', '진행',
        '검토', '제안', '우선순위', '요약', '보고', '질문', '아이디어', '발표', '승인', '과제', '피드백', '출시', '기한', '정리',
        '논의', '합의', '결론', '개선', '자료', '팀', '고객', '계약', '견적', '납기', '품질', '개발', '설계', '사양', '시험',
        '출장', '회사', '부서', '직원', '상사', '상담', '연락', '변경', '추가', '삭제', '수정', '완료', '시작', '종료', '준비',
        '확정', '다음 주', '이번 주', '내일', '오전', '오후', '참석', '불참', '설명', '이유', '결과', '분석', '전략', '매출',
        '이익', '비용', '기획', '영업', '회의실', '안건', '일정표', '감사합니다', '수고하셨습니다', '부탁드립니다', '미팅',
        '프로젝트', '리뷰', '디자인', '테스트', '데이터', '메일', '리스크', '지원', '매니저', '클라이언트', '프레젠테이션',
        '아젠다', '마일스톤', '업무', '성과', '목록'],
    3: ['会议', '计划', '决定', '讨论', '纪要', '截止', '负责', '目标', '预算', '共享', '进度', '任务', '下一步', '反馈',
        '优先级', '方案', '总结', '确认', '问题', '发布', '评审', '想法', '结论', '汇报', '安排', '客户', '合同', '报价',
        '交付', '质量', '开发', '设计', '需求', '测试', '出差', '公司', '部门', '同事', '领导', '沟通', '联系', '变更',
        '增加', '删除', '修改', '完成', '开始', '结束', '准备', '下周', '本周', '明天', '上午', '下午', '说明', '原因',
        '结果', '战略', '销售', '利润', '成本', '项目', '团队', '上线', '数据', '邮件', '风险', '支持', '经理', '演示',
        '议程', '里程碑', '复盘'],
}

latin = json.load(open(REPO / 'assets/glyphs/handwritten.json'))
kana = json.load(open(REPO / 'assets/glyphs/kana.json'))
hangul = json.load(gzip.open(REPO / 'assets/glyphs/hangul.json.gz'))
kanji = json.load(gzip.open(REPO / 'assets/glyphs/kanji.json.gz'))


def thin(stroke, gap=0.03):
    """Keep points at least `gap` apart, and the first and last, so a stroke keeps its shape in fewer points.
    Dots (umlauts, accents' ends) keep both their points."""
    out = [stroke[0]]
    for p in stroke[1:-1]:
        if math.dist(p, out[-1]) >= gap:
            out.append(p)
    out.append(stroke[-1])
    return out


def from_hanzi_space(strokes):
    # hanzi-writer-data and the Hangul set: 1024 to the em, y up from a baseline 124 below.
    return [[(x / 1024 * 1.08 - 0.03, (900 - y) / 1024 * 1.08 - 0.02) for x, y in s] for s in strokes]


def glyph(ch):
    """Strokes in em units, y down with the baseline at 0.88, and the advance."""
    if ch in latin:
        return latin[ch]['strokes'], latin[ch]['advance']
    if ch in kana:
        return kana[ch]['strokes'], 1.0
    if ch in hangul:
        return from_hanzi_space(hangul[ch]), 1.0
    p = HANZI / f'{ch}.json'
    if p.exists():
        return from_hanzi_space(json.load(open(p))), 1.0
    if ch in kanji:
        return from_hanzi_space(kanji[ch]), 1.0
    return None


chars, index = [], {}
words, seen, dropped = [], set(), []
for lang, ws in WORDS.items():
    for w in ws:
        # A word spelled the same in two languages (or twice) is kept once.
        if w.casefold() in seen:
            continue
        if any(glyph(ch) is None for ch in w):
            dropped.append(w)
            continue
        seen.add(w.casefold())
        ids = []
        for ch in w:
            if ch not in index:
                index[ch] = len(chars)
                chars.append(ch)
            ids.append(index[ch])
        words.append((lang, ids))
if dropped:
    print('left out, no strokes for a character:', ' '.join(dropped))

out = bytearray(struct.pack('<H', len(chars)))
for ch in chars:
    strokes, adv = glyph(ch)
    strokes = [thin(s) for s in strokes if len(s) > 0]
    strokes = [s if len(s) > 1 else [s[0], (s[0][0] + 0.02, s[0][1])] for s in strokes]
    out += struct.pack('<HB', round(adv * 1000), len(strokes))
    for s in strokes:
        out += struct.pack('<B', min(len(s), 255))
        for x, y in s[:255]:
            q = lambda v: max(0, min(255, round((v + 0.2) / 1.6 * 255)))
            out += struct.pack('<BB', q(x), q(y))
out += struct.pack('<H', len(words))
for lang, ids in words:
    out += struct.pack('<BB', lang, len(ids)) + b''.join(struct.pack('<H', i) for i in ids)
OUT.write_bytes(bytes(out))
print(f'{len(words)} words ({", ".join(str(sum(1 for l, _ in words if l == k)) for k in WORDS)}), {len(chars)} glyphs, {OUT.stat().st_size} bytes')
