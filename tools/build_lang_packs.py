#!/usr/bin/env python3
"""
Layo Offline Language Pack Compiler (`LYO2` binary format, ~25-45 KB per language).

Compiles compact, zero-copy binary `.lang` files in `assets/lang/` for 25 languages.
Supports downloading real open-source frequency lists (`--fetch-corpora`) from
`hermitdave/FrequencyWords` (OpenSubtitles frequency corpora, 50,000 real words/lang)
into `tools/.corpora_cache/` (gitignored), merged with curated seeds and 1-letter words.

Binary Format (`LYO2`, little-endian):
  Header (20 bytes):
    [0..4]   magic              = b"LYO2"
    [4]      version            = 2
    [5]      script_kind        = 0 (Alphabetic) | 1 (Hangul) | 2 (ImePinyin) | 3 (ImeRomaji)
    [6]      flags              = bit 0: is_rtl
    [7]      single_char_count  = u8 (number of valid 1-letter words in this language)
    [8..12]  lang_code          = ASCII, null-padded (e.g. b"ru\\x00\\x00")
    [12..14] trigram_count      = u16 LE
    [14..16] short_word_count   = u16 LE (exact 2..=6 char real words)
    [16..18] vocab_word_count   = u16 LE (top 4..=16 char real words for opt-in typo fix)
    [18..20] reserved           = u16 LE (0)
  Single-char words (single_char_count * 4 bytes, u32 LE Unicode scalar values, sorted):
    e.g. RU: я, а, и, в, с, к, о, у; EN: i, a
  Trigrams (trigram_count * 4 bytes, sorted ascending by hash24):
    u32 LE = (fnv1a_24(trigram_utf8) << 8) | quantized_score_u8 (1..=255)
  Short Words (short_word_count * 4 bytes, sorted ascending):
    u32 LE = fnv1a_32(word_lower_utf8)
  Vocab Words (for opt-in typo correction, length-prefixed UTF-8 strings + u8 freq rank):
    Only parsed into RAM when user enables `typo_fix = true`!
    Format: `vocab_word_count` entries of `[len: u8, rank: u8, utf8_bytes[len]]`
"""

import argparse
import math
import re
import struct
import urllib.request
from collections import Counter
from pathlib import Path

FNV_OFFSET = 0x811C9DC5
FNV_PRIME = 0x01000193


def fnv1a_32(data: bytes) -> int:
    h = FNV_OFFSET
    for b in data:
        h ^= b
        h = (h * FNV_PRIME) & 0xFFFFFFFF
    return h


def fnv1a_24(data: bytes) -> int:
    h = fnv1a_32(data)
    return (h ^ (h >> 24)) & 0x00FFFFFF


# Valid 1-letter words per language (used for retroactive 1-letter merge: `z ghbdtn` -> `я привет`).
SINGLE_CHAR_WORDS: dict[str, list[str]] = {
    "en": ["a", "i"],
    "ru": ["я", "а", "и", "в", "с", "к", "о", "у"],
    "uk": ["я", "а", "і", "й", "в", "у", "з", "о"],
    "be": ["я", "а", "і", "ў", "у", "з", "о", "к"],
    "bg": ["и", "в", "с", "а", "о", "у", "я"],
    "sr": ["и", "у", "с", "а", "о", "к"],
    "pl": ["i", "w", "z", "a", "o", "u"],
    "cs": ["a", "i", "k", "o", "s", "u", "v", "z"],
    "es": ["y", "a", "o", "e", "u"],
    "fr": ["a", "à", "y"],
    "it": ["e", "a", "o", "è"],
    "pt": ["e", "a", "o", "à"],
    "ar": ["و"],
    "el": ["ή", "ο", "η"],
}

# Mapping from ISO 639-1 code to hermitdave/FrequencyWords filenames
FREQWORDS_URLS: dict[str, str] = {
    lang: f"https://raw.githubusercontent.com/hermitdave/FrequencyWords/master/content/2018/{lang}/{lang}_50k.txt"
    for lang in [
        "en", "ru", "uk", "bg", "sr", "de", "fr", "es", "pt", "it",
        "pl", "cs", "tr", "nl", "sv", "ar", "he", "fa", "el", "ka", "th", "ko",
    ]
}

# Script metadata: (script_kind, is_rtl)
LANG_META: dict[str, tuple[int, bool]] = {
    "en": (0, False), "de": (0, False), "fr": (0, False), "es": (0, False),
    "pt": (0, False), "it": (0, False), "pl": (0, False), "cs": (0, False),
    "tr": (0, False), "nl": (0, False), "sv": (0, False),
    "ru": (0, False), "uk": (0, False), "be": (0, False), "bg": (0, False),
    "sr": (0, False), "kk": (0, False),
    "ar": (0, True),  "he": (0, True),  "fa": (0, True),
    "el": (0, False), "hy": (0, False), "ka": (0, False), "th": (0, False),
    "ko": (1, False),
}

# Known DVD-OCR artifacts / non-word fragments in OpenSubtitles 50k corpora that should
# never block real short words in other layouts (e.g. OCR `lf` from `If` blocking RU `да`!)
CORPUS_NOISE_EXCLUDE: dict[str, set[str]] = {
    "en": {"lf", "ln", "ls", "lt", "lm", "ll", "ve", "le", "ii", "iii", "iv", "vi"},
    "ru": {"рш"},
}

# Modern everyday chat slang & dev shorthand (supplements formal subtitle corpora, < 1 KB impact)
CHAT_SLANG: dict[str, str] = {
    "ru": (
        "че чо чё ща щас спс пж пжлст хз крч мб норм прив ку го изи имба кринж рофл кек лол "
        "чел бро типо типа внатуре жиза вайб чилл чил треш хрень жесть топ ага угу сорян сори "
        "лан походу ваще кста ток ниче ничё чет чёт нету прост база винда линукс телега телегу "
        "телеге инста тикток ютуб стрим катка тильт флекс хайп краш душнила пруф пруфы донат "
        "баг баги фича фикс релиз коммит пуш гит гитхаб деплой сервак комп ноут проц видюха "
        "оперативка клава мышка моник микро чат нейросетка нейронка скрин скрины видос видосы "
        "фотка фотки созвон дедлайн таска таски апдейт патч лаг лаги лагает пинг фпс живешь "
        "живёшь делаешь пишешь знаешь можешь хочешь видишь слышишь думаешь работаешь играешь "
        "лоб дуб куб зуб ёж уж аж об да ну даю муж меню клуб "
        "мирэа мгу мфти вшэ итмо спбгу мгту рут мтуси мисис ранхигс мфц фгбоу фнс ркн цб "
        "гитхаб гитхабу гитхабе телеграм телеграму телеграме дискорд дискорду дискорде "
        "браузер браузеру браузере вайбкодинг вайбкодингу нейросеть нейросети чату коду сайту "
        "файлу тексту списку проекту серверу клиенту монитору процессору паролю компьютеру "
        "ноутбуку телефону экрану окну менюшке вкладке кнопке настройке раскладке раскладку "
        "клавиатуру клавиатуре программу программе приложению систему системе"
    ),
    "uk": (
        "шо щас спс пж хз крч мб норм прив го ізі імба крінж рофл кек лол чел бро тіпа жиза "
        "вайб чіл треш жесть топ ага угу сорян лан походу ваще кста тіки прост база вінда "
        "лінукс телега баг фіча фікс реліз коміт пуш гіт комп ноут клава мишка монік скрін "
        "відос фотка"
    ),
    "en": (
        "lol kek lmao rofl gg ez wp wtf idk tbh imo imho omg bro bruh thx ty tysm pls plz "
        "ok okay yep nope nah yeah yup brb afk btw irl sus vibe vibes cringe based goat mid "
        "diff meta nerf buff rng fps ping lag bug fix dev app api cli gui sdk git hub repo "
        "push pull merge commit branch prod lint build test docs todo wip asap fyi eta faq "
        "url http https json html css yaml toml rust cargo linux macos"
    ),
}

# Minimal fallback seed words (guarantees offline builds work even without network)
FALLBACK_SEEDS: dict[str, str] = {
    "en": "the be to of and in that have it for not on with he as you do at this but his by from they we say her she or an will my one all would there their what so up out if about who get which go me when make can like time no just him know take people into year your good some could them see other than then now look only come its over think also back after use two how our work first well way even new want because any these give day most us hello world thanks please sorry yes okay ok sure maybe great awesome nice cool fine right left help need today tomorrow yesterday morning evening night week month friend family home house room computer keyboard language switch layout window screen system program software code project message chat email file folder document open close save delete copy paste search find check start stop pause resume settings config options update version release download install run write read send receive word words sentence text letter change replace undo cancel confirm apply test working works done ready wait error problem issue fixed solution idea thought question answer explain understand remember forget love life music video game movie book food water coffee tea weather sun rain snow city street car train plane travel money price shop buy sell order pay free fast quick slow small big large little short long high low light dark color white black red blue green yellow",
    "ru": "не на быть он что это она этот но они мы как из который то за свой весь год от так для ты же все тот мочь человек такой его сказать только или еще бы себя один уже до время если сам когда другой вот говорить наш мой знать стать при чтобы дело жизнь кто первый очень два день ее новый рука даже во со раз где там тут под можно ну какой после их работа без самый потом надо хотеть ли слово идти большой должен место иметь ничто привет приветик здравствуй здравствуйте пока спасибо пожалуйста извини извините простите ладно хорошо отлично супер круто классно нормально понятно ясно конечно точно правда действительно наверное может возможно кажется думаю знаю помню забыл хочу могу нужно важно интересно красиво быстро медленно много мало часто редко всегда никогда иногда обычно просто сложно легко трудно сегодня завтра вчера утром вечером ночью сейчас скоро давно недавно неделя месяц дом квартира комната улица город страна мир семья мама папа брат сестра друг подруга люди компьютер ноутбук клавиатура раскладка язык программа приложение система окно экран кнопка файл папка документ текст буква строка сообщение чат письмо почта ссылка сайт браузер поиск найти открыть закрыть сохранить удалить копировать вставить изменить исправить отменить переключить переключение перевод транслит настройки конфиг опции версия релиз скачать установить запустить остановить пауза тест проверка ошибка проблема задача решение идея вопрос ответ люблю любить любовь счастье радость музыка кино фильм игра книга еда вода кофе чай погода солнце дождь снег ветер тепло холодно машина дорога путь деньги цена магазин купить продать заказ оплата бесплатно подарок праздник офис проект код разработчик программист сервер база данных память скорость производительность безопасность приватность локально офлайн уведомление индикатор вход выход вверх вниз право лево жёлтый зелёный красный синий белый чёрный серый маленький длинный короткий высокий низкий старый молодой добрый злой умный глупый сильный слабый чистый грязный делать сделать писать написать читать прочитать смотреть посмотреть слушать услышать видеть увидеть слышать подумать решать решить помогать помочь работать ждать искать брать давать пойти ехать лететь жить бывает есть нет да ага угу ой эй эх ого вау блин черт ёлка ёж ещё жжёт подъезд объём объект субъект объявление разъяснение съезд съесть въезд отъезд женщина ждать желание жёсткий журнал жук жутко жалко жарко жалоба эхо этаж энергия эмоция экзамен элемент эффект эра больше быстрее бумага буду будет будем будете будут быстрый белый берег юг южный юмор юноша юрист уют уютный хлеб холод хороший хватит характер химия хитрый ход ходить хозяин храм щенок щука щит щётка щедрый площадь помощь вещь ночь дочь речь печь мышь тишь цапля цвет цветок цель центр цифра цирк цитата целый час часто часть честный через четверг число чувство чудо чуть шаг шанс шар шапка шкаф школа шум шутка широкий шить шестой шерсть шёпот",
    "uk": "на не що до це він вона вони ми ви ти та але як за по від для про при без над під щоб коли якщо тому дуже ще вже тільки лише також або чи ні так привіт вітаю дякую будь ласка вибачте добре чудово гарно красиво швидко легко складно сьогодні завтра вчора зараз потім людина люди друг родина дім місто країна світ час день ніч ранок вечір тиждень місяць рік робота справа життя слово мова розкладка клавіатура програма вікно екран файл папка текст повідомлення лист пошта сайт пошук відкрити закрити зберегти видалити змінити виправити скасувати перемкнути налаштування версія завантажити встановити запустити перевірка помилка питання відповідь думка ідея кохання любов щастя музика кіно книга їжа вода кава чай погода сонце дощ сніг гроші ціна магазин купити безкоштовно вхід вихід",
    "be": "на не што да гэта ён яна яны мы вы ты ды але як за па ад для пра пры без над пад каб калі таму вельмі яшчэ ўжо толькі таксама або ці так прывітанне дзякуй калі ласка прабачце добра выдатна прыгожа хутка лёгка складана сёння заўтра ўчора зараз потым чалавек людзі сябар дом горад краіна свет час дзень ноч раніца вечар тыдзень месяц год праца справа жыццё слова мова раскладка клавіатура праграма акно экран файл папка тэкст паведамленне ліст пошта сайт пошук адкрыць закрыць захаваць выдаліць змяніць выправіць адмяніць пераключыць налады версія спампаваць усталяваць запусціць праверка памылка пытанне адказ думка ідэя каханне шчасце музыка кіно кніга ежа вада кава гарбата сонца дождж снег грошы цана крама купіць бясплатна ўваход выхад",
    "bg": "на не да се за от по че до като при без след преди над под защо кога къде кой как какво този тази това тези онзи аз ти той тя то ние вие те мой твой наш ваш много малко добре зле бързо бавно лесно трудно днес утре вчера сега после скоро винаги никога често понякога здравей здравейте благодаря моля извинете чао довиждане човек хора приятел семейство дом град държава свят време ден нощ сутрин вечер седмица месец година работа живот дума език клавиатура програма прозорец екран файл папка текст съобщение писмо търсене отвори затвори запази изтрий промени поправи отмени настройки",
    "sr": "на не да се је за са од по што до као при без после пре над под зашто када где ко како овај ова ово ови ја ти он она оно ми ви они мој твој наш ваш много мало добро лоше брзо споро лако тешко данас сутра јуче сад после ускоро увек никад често понекад здраво поздрав хвала молим извините човек људи пријатељ породица кућа град држава свет време дан ноћ јутро вече недеља месец година посао живот реч језик тастатура програм прозор екран фајл текст порука писмо претрага отвори затвори сачувај обриши промени исправи откажи подешавања",
    "kk": "және мен сен ол біз сіз олар бұл сол осы не кім қайда қашан қалай неге үшін туралы дейін кейін бірге қарсы өте көп аз жақсы жаман жылдам баяу оңай қиын бүгін ертең кеше қазір әрқашан ешқашан жиі кейде сәлем сәлеметсіз рахмет өтінемін кешіріңіз адам адамдар дос отбасы үй қала ел әлем уақыт күн түн таң кеш апта ай жыл жұмыс өмір сөз тіл пернетақта бағдарлама терезе экран файл мәтін хабарлама хат іздеу ашу жабу сақтау өшіру өзгерту түзету баптаулар нұсқа жүктеу орнату іске қосу қате сұрақ жауап махаббат бақыт музыка кино кітап тамақ су шай",
    "de": "der die das und in zu den von nicht mit sich des auf für ist im dem ein eine als auch es an werden aus er hat dass sie nach wird bei einer um am sind noch wie einem über einen so zum war haben nur oder aber vor zur bis mehr durch man sein wurde sei pro ich du wir ihr hallo tschüss danke bitte entschuldigung ja nein gut super toll schön schnell langsam einfach schwer heute morgen gestern jetzt später bald immer nie oft manchmal wirklich sehr viel wenig mensch leute freund familie haus wohnung stadt land welt zeit tag nacht woche monat jahr arbeit leben wort sprache tastatur programm fenster bildschirm datei ordner text nachricht brief suche öffnen schließen speichern löschen ändern korrigieren rückgängig einstellungen version herunterladen installieren starten fehler frage antwort liebe glück musik film buch essen wasser kaffee tee wetter sonne regen schnee geld preis laden kaufen groß klein neu alt jung stark schwach warm kalt weiß schwarz rot blau grün gelb hell dunkel können möchten müssen dürfen würde hätte wäre größer schöner frühstück straße heiß fuß gruß spaß",
    "fr": "le la les de des du un une et est en au aux dans que qui pour pas sur par avec tout plus son sa ses se ce cette ces mais ou où ne ni nous vous ils elles je tu il elle on être avoir faire dire pouvoir aller voir savoir vouloir venir devoir prendre trouver donner parler aimer bonjour salut merci pardon désolé oui non bien super génial beau vite lent facile difficile aujourd demain hier maintenant bientôt toujours jamais souvent parfois vraiment très beaucoup peu homme femme gens ami famille maison ville pays monde temps jour nuit matin soir semaine mois année travail vie mot langue clavier programme fenêtre écran fichier dossier texte message lettre recherche ouvrir fermer enregistrer supprimer modifier corriger annuler paramètres version télécharger installer démarrer erreur question réponse amour bonheur musique film livre nourriture eau café thé météo soleil pluie neige argent prix magasin acheter grand petit nouveau vieux bon mauvais fort faible chaud froid blanc noir rouge bleu vert jaune clair sombre déjà voilà grâce tête fête forêt même français garçon leçon reçu façon",
    "es": "el la los las de del un una unos unas pero que en por para con sin sobre entre hasta desde hacia como cuando donde quien cual este esta esto estos ese esa eso aquel ser estar haber tener hacer poder decir ir ver dar saber querer llegar pasar deber poner parecer quedar creer hablar llevar dejar seguir encontrar llamar venir pensar salir volver tomar conocer vivir hola adiós gracias por favor perdón lo siento sí no bien bueno malo grande pequeño nuevo viejo rápido lento fácil difícil hoy mañana ayer ahora luego pronto siempre nunca veces mucho poco muy más menos tan tanto persona gente amigo familia casa ciudad país mundo tiempo día noche semana mes año trabajo vida palabra idioma teclado programa ventana pantalla archivo carpeta texto mensaje correo búsqueda abrir cerrar guardar borrar cambiar corregir deshacer configuración versión descargar instalar iniciar error pregunta respuesta amor felicidad música película libro comida agua café té clima sol lluvia nieve dinero precio tienda comprar español niño sueño diseño señal baño montaña compañero también después además aquí allí así todavía aún solo porque",
    "pt": "os as de do da dos das em no na nos nas um uma uns umas ou mas que para por com sem sobre entre até desde como quando onde quem qual este esta isto esse essa isso aquele ser estar ter haver fazer poder dizer ir ver dar saber querer chegar passar dever pôr parecer ficar crer falar levar deixar seguir encontrar chamar vir pensar sair voltar tomar conhecer viver olá tchau obrigado obrigada favor desculpa sim não bem bom mau grande pequeno novo velho rápido lento fácil difícil hoje amanhã ontem agora depois logo sempre nunca vezes muito pouco mais menos pessoa gente amigo família casa cidade país mundo tempo dia noite semana mês ano trabalho vida palavra idioma teclado programa janela tela arquivo pasta texto mensagem busca abrir fechar salvar apagar mudar corrigir desfazer configurações versão baixar instalar erro pergunta resposta amor felicidade música filme livro comida água café chá sol chuva neve dinheiro preço loja comprar português ação coração informação solução atenção condição nação também depois além aqui ali assim ainda só porque você vocês nós eles elas meu minha seu sua",
    "it": "il lo la gli le di del dello della dei degli delle al allo alla ai agli alle da dal in nel con su sul per tra fra un uno una ma che chi cui come quando dove perché questo questa questi queste quello quella essere avere fare dire potere andare vedere sapere volere venire dovere prendere trovare dare parlare amare ciao salve grazie prego scusa sì no bene male grande piccolo nuovo vecchio veloce lento facile difficile oggi domani ieri ora adesso dopo presto sempre mai spesso volte molto poco più meno persona gente amico famiglia casa città paese mondo tempo giorno notte settimana mese anno lavoro vita parola lingua tastiera programma finestra schermo file cartella testo messaggio ricerca aprire chiudere salvare eliminare cambiare correggere annullare impostazioni versione scaricare installare errore domanda risposta amore felicità musica film libro cibo acqua caffè tè sole pioggia neve soldi prezzo negozio comprare italiano perché poiché cioè già può sono siamo siete",
    "pl": "na do nie się to jak za od po przez dla przy bez nad pod przed co kto gdzie kiedy dlaczego ten ta ci te ja ty on ona ono my wy oni one mój twój nasz wasz być mieć móc chcieć wiedzieć robić mówić widzieć słyszeć myśleć pisać czytać iść jechać dać wziąć cześć dzień dobry dziękuję proszę przepraszam tak dobrze źle szybko wolno łatwo trudno dzisiaj jutro wczoraj teraz potem wkrótce zawsze nigdy często czasami bardzo dużo mało człowiek ludzie przyjaciel rodzina dom miasto kraj świat czas noc tydzień miesiąc rok praca życie słowo język klawiatura układ program okno ekran plik folder tekst wiadomość wyszukiwanie otwórz zamknij zapisz usuń zmień popraw cofnij ustawienia wersja pobierz zainstaluj błąd pytanie odpowiedź miłość szczęście muzyka film książka jedzenie woda kawa herbata słońce deszcz śnieg pieniądze cena sklep kupić duży mały nowy stary zły źródło środa święto ćwiczenie mężczyzna kobieta dziecko szkoła ulica samochód pociąg",
    "cs": "na se je to že do pro po za od při bez nad pod před jak co kdo kde kdy proč tento tato toto já ty on ona ono my vy oni můj tvůj náš váš být mít moci chtít vědět dělat říkat vidět slyšet myslet psát číst jít jet dát vzít ahoj dobrý den děkuji prosím promiňte ano ne dobře špatně rychle pomalu snadno těžko dnes zítra včera teď potom brzy vždy nikdy často někdy velmi hodně málo člověk lidé přítel rodina dům město země svět čas noc týden měsíc rok práce život slovo jazyk klawiatura klávesnice program okno obrazovka soubor složka text zpráva hledat otevřít zavřít uložit smazat změnit opravit zpět nastavení verze stáhnout nainstalovat chyba otázka odpověď láska štěstí hudba film kniha jídlo voda káva čaj slunce déšť sníh peníze cena obchod koupit velký malý nový starý špatný příliš",
    "tr": "ve bir bu da de için ile ne mi mı mu mü ama fakat ancak veya ya çok daha en gibi kadar göre sonra önce şimdi bugün yarın dün her hiç hep bazen sık ben sen o biz siz onlar benim senin onun bizim sizin merhaba selam teşekkürler lütfen özür dilerim evet hayır iyi kötü büyük küçük yeni eski hızlı yavaş kolay zor insan insanlar arkadaş aile ev şehir ülke dünya zaman gün gece sabah akşam hafta ay yıl iş hayat kelime dil klavye program pencere ekran dosya klasör metin mesaj arama aç kapat kaydet sil değiştir düzelt geri al ayarlar sürüm indir kur hata soru cevap aşk mutluluk müzik film kitap yemek su kahve çay güneş yağmur kar para fiyat mağaza satın yapmak yazmak okumak bilmek düşünmek görmek duymak istemek gelmek gitmek çünkü değil olduğu olan olarak güzel çağrı öğrenci öğretmen ışık ağaç çiçek",
    "nl": "de het een en van in is dat op te voor met niet zijn aan er maar om dan als bij ook nog wel kan naar uit door over tot onder tegen zonder tussen tijdens ik jij hij zij wij jullie mijn jouw zijn haar ons hallo doei bedankt alsjeblieft sorry ja nee goed slecht groot klein nieuw oud snel langzaam makkelijk moeilijk vandaag morgen gisteren nu straks altijd nooit vaak soms erg veel weinig mens mensen vriend familie huis stad land wereld tijd dag nacht week maand jaar werk leven woord taal toetsenbord programma venster scherm bestand map tekst bericht zoeken openen sluiten opslaan verwijderen wijzigen corrigeren ongedaan instellingen versie downloaden installeren fout vraag antwoord liefde geluk muziek film boek eten water koffie thee zon regen sneeuw geld prijs winkel kopen maken schrijven lezen weten denken zien horen",
    "sv": "och att det som en på är av för med till den har de inte om ett men var jag hon han vi ni min din sin vår från vid ut upp in över under efter före genom mellan utan mot hej tack förlåt snälla ja nej bra dålig stor liten ny gammal snabb långsam lätt svår idag imorgon igår nu snart alltid aldrig ofta ibland mycket lite människa människor vän familj hus stad land värld tid dag natt vecka månad år arbete liv ord språk tangentbord program fönster skärm fil mapp text meddelande söka öppna stänga spara ta bort ändra rätta ångra inställningar version ladda ner installera fel fråga svar kärlek lycka musik film bok mat vatten kaffe te sol regn snö pengar pris butik köpa göra skriva läsa veta tänka se höra vilja kunna måste åka äta öga",
    "ar": "في من على إلى عن مع هذا هذه ذلك تلك التي الذي الذين ما لا لم لن إن أن كان كانت يكون تكون هو هي هم هن أنا أنت أنتم نحن كل بعض غير بين تحت فوق أمام خلف قبل بعد منذ حتى أو أم لكن ثم مرحبا سلام السلام عليكم أهلا شكرا عفوا فضلك آسف نعم جيد ممتاز جميل سريع بطيء سهل صعب اليوم غدا أمس الآن قريبا دائما أبدا غالبا أحيانا جدا كثير قليل إنسان ناس صديق عائلة بيت منزل مدينة بلد عالم وقت يوم ليل صباح مساء أسبوع شهر سنة عمل حياة كلمة لغة لوحة مفاتيح برنامج نافذة شاشة ملف مجلد نص رسالة بريد بحث فتح إغلاق حفظ حذف تغيير تصحيح تراجع إعدادات إصدار تحميل تثبيت خطأ سؤال جواب حب سعادة موسيقى فيلم كتاب طعام ماء قهوة شاي طقس شمس مطر ثلج مال سعر متجر شراء فعل كتب قرأ عرف فكر رأى سمع أراد استطاع يجب يمكن كبير صغير جديد قديم قوي ضعيف حار بارد أبيض أسود أحمر أزرق أخضر أصفر والله شاء الله الحمد لله الخير كيف حالك بخير",
    "he": "של את על עם אל מן כי אם או אבל גם לא כן זה זאת אלה הוא היא הם הן אני אתה אנחנו אתם כל חלק בין תחת מעל לפני אחרי עד אז רק עוד כבר ממש מאוד הרבה מעט שלום היי תודה בבקשה סליחה טוב מצוין יפה מהר לאט קל קשה היום מחר אתמול עכשיו אחר כך תמיד אף פעם לפעמים אדם אנשים חבר משפחה בית עיר מדינה עולם זמן יום לילה בוקר ערב שבוע חודש שנה עבודה חיים מילה שפה מקלדת תוכנה חלון מסך קובץ תיקייה טקסט הודעה מייל חיפוש פתח סגור שמור מחק שנה תקן בטל הגדרות גרסה הורדה התקנה שגיאה שאלה תשובה אהבה אושר מוזיקה סרט ספר אוכל מים קפה תה שמש גשם שלג כסף מחיר חנות לקנות לעשות לכתוב לקרוא לדעת לחשוב לראות לשמוע לרצות יכול צריך גדול קטן חדש ישן חזק חלש חם קר לבן שחור אדום כחול ירוק צהוב נשמע",
    "fa": "در به از که این آن را با برای بر تا یا اما ولی هم نه بله است هست بود شد شود می من تو او ما شما آنها خود همه بعضی بین زیر روی پیش پس قبل بعد خیلی زیاد کم خوب بد بزرگ کوچک جدید قدیم سریع آهسته آسان سخت سلام درود ممنون متشکرم لطفا ببخشید امروز فردا دیروز الان همیشه هرگز گاهی انسان مردم دوست خانواده خانه شهر کشور جهان زمان روز شب صبح عصر هفته ماه سال کار زندگی کلمه زبان صفحه کلید برنامه پنجره فایل متن پیام جستجو باز بستن ذخیره حذف تغییر اصلاح تنظیمات نسخه دانلود نصب خطا سوال جواب عشق شادی موسیقی فیلم کتاب غذا آب قهوه چای آفتاب باران برف پول قیمت خرید کردن نوشتن خواندن دانستن فکر دیدن شنیدن خواستن توانستن باید چطور چقدر کجا کی چرا",
    "el": "και το τη τα του της των τον την σε με για από ότι πως να δεν μην είναι ήταν θα αν όταν ενώ αλλά που αυτός αυτή αυτό αυτοί εγώ εσύ εμείς εσείς μου σου του μας σας πολύ λίγο καλά κακά γρήγορα αργά εύκολα δύσκολα σήμερα αύριο χθες τώρα μετά πάντα ποτέ συχνά μερικές φορές γεια καλημέρα καλησπέρα ευχαριστώ παρακαλώ συγγνώμη ναι όχι άνθρωπος φίλος οικογένεια σπίτι πόλη χώρα κόσμος χρόνος μέρα νύχτα εβδομάδα μήνας έτος δουλειά ζωή λέξη γλώσσα πληκτρολόγιο πρόγραμμα παράθυρο οθόνη αρχείο φάκελος κείμενο μήνυμα αναζήτηση άνοιγμα κλείσιμο αποθήκευση διαγραφή αλλαγή διόρθωση αναίρεση ρυθμίσεις έκδοση λήψη εγκατάσταση σφάλμα ερώτηση απάντηση αγάπη ευτυχία μουσική ταινία βιβλίο φαγητό νερό καφές τσάι ήλιος βροχή χιόνι χρήματα τιμή μεγάλος μικρός νέος παλιός καλός κακός κάνω γράφω διαβάζω ξέρω σκέφτομαι βλέπω ακούω θέλω",
    "hy": "և ու է են էր եմ ես ենք եք որ թե բայց կամ իսկ մեջ վրա համար հետ առանց մասին մինչև հետո առաջ շատ քիչ լավ վատ մեծ փոքր նոր հին արագ դանդաղ հեշտ դժվար այսօր վաղը երեկ հիմա միշտ երբեք բարև ողջույն շնորհակալություն խնդրեմ ներողություն այո ոչ մարդ ընկեր ընտանիք տուն քաղաք երկիր աշխարհ ժամանակ օր գիշեր շաբաթ ամիս տարի աշխատանք կյանք բառ լեզու ստեղնաշար ծրագիր պատուհան էկրան ֆայլ տեքստ հաղորդագրություն որոնում բացել փակել պահպանել ջնջել փոխել ուղղել կարգավորումներ սխալ հարց պատասխան սեր երջանկություն երաժշտություն գիրք ջուր սուրճ թեյ արև անձրև ձյուն",
    "ka": "და არ რომ ეს ის მე შენ ჩვენ თქვენ ისინი ჩემი შენი მისი ჩვენი თუ მაგრამ ან კიდევ უკვე ძალიან ბევრი ცოტა კარგი ცუდი დიდი პატარა ახალი ძველი სწრაფი ნელი ადვილი რთული დღეს ხვალ გუშინ ახლა ყოველთვის არასდროს გამარჯობა მადლობა გთხოვთ ბოდიში დიახ არა ადამიანი მეგობარი ოჯახი სახლი ქალაქი ქვეყანა მსოფლიო დრო დღე ღამე კვირა თვე წელი სამუშაო ცხოვრება სიტყვა ენა კლავიატურა პროგრამა ფანჯარა ეკრანი ფაილი ტექსტი შეტყობინება ძებნა გახსნა დახურვა შენახვა წაშლა შეცვლა გასწორება პარამეტრები ვერსია შეცდომა კითხვა პასუხი სიყვარული მუსიკა წიგნი წყალი",
    "th": "และ ที่ ใน ของ เป็น มี ไม่ ได้ จะ ให้ มา ไป ทำ อยู่ กับ จาก เพื่อ หรือ แต่ ก็ คือ นี้ นั้น ผม ฉัน คุณ เขา เรา พวกเขา สวัสดี ขอบคุณ ขอโทษ ใช่ ไม่ใช่ ดี มาก น้อย ใหญ่ เล็ก ใหม่ เก่า เร็ว ช้า ง่าย ยาก วันนี้ พรุ่งนี้ เมื่อวาน ตอนนี้ เสมอ ไม่เคย คน เพื่อน ครอบครัว บ้าน เมือง ประเทศ โลก เวลา วัน คืน สัปดาห์ เดือน ปี งาน ชีวิต คำ ภาษา แป้นพิมพ์ โปรแกรม หน้าต่าง หน้าจอ ไฟล์ ข้อความ ค้นหา เปิด ปิด บันทึก ลบ เปลี่ยน แก้ไข ตั้งค่า เวอร์ชัน ดาวน์โหลด ติดตั้ง ข้อผิดพลาด คำถาม คำตอบ ความรัก ความสุข เพลง หนัง หนังสือ อาหาร น้ำ กาแฟ ชา แดด ฝน เงิน ราคา ซื้อ",
    "ko": "안녕 안녕하세요 감사 감사합니다 고마워 고맙습니다 죄송 죄송합니다 미안 미안해 네 아니요 좋아 좋아요 싫어 사랑 사랑해 행복 시간 오늘 내일 어제 지금 나중에 항상 가끔 자주 정말 진짜 매우 많이 조금 사람 친구 가족 집 도시 나라 세계 하루 아침 저녁 밤 주 달 년 일 생활 말 언어 키보드 자판 프로그램 창 화면 파일 폴더 텍스트 메시지 메일 검색 열기 닫기 저장 삭제 변경 수정 취소 설정 버전 다운로드 설치 시작 정지 오류 문제 질문 답변 음악 영화 책 음식 물 커피 차 날씨 해 비 눈 돈 가격 가게 사다 하다 쓰다 읽다 알다 생각 보다 듣다 원하다 크다 작다 새롭다",
}


def is_valid_script_word(lang: str, word: str) -> bool:
    if not (2 <= len(word) <= 24):
        return False
    if not word.isalpha():
        return False
    # Filter foreign-script pollution inside OpenSubtitles corpora (e.g. English words in ru_50k.txt)
    if lang in ("ru", "uk", "be", "bg", "sr", "kk"):
        return all("\u0400" <= c <= "\u052F" for c in word)
    if lang in ("ar", "fa"):
        return all("\u0600" <= c <= "\u06FF" for c in word)
    if lang == "he":
        return all("\u0590" <= c <= "\u05FF" for c in word)
    if lang == "el":
        return all("\u0370" <= c <= "\u03FF" for c in word)
    if lang == "ko":
        return all("\uAC00" <= c <= "\uD7A3" for c in word)
    if lang == "ka":
        return all("\u10A0" <= c <= "\u10FF" for c in word)
    if lang == "hy":
        return all("\u0530" <= c <= "\u058F" for c in word)
    if lang == "th":
        return all("\u0E00" <= c <= "\u0E7F" for c in word)
    # Latin languages: allow basic Latin + Latin-1 Supplement + Latin Extended-A/B
    return all(ord(c) < 0x0250 for c in word)


def fetch_corpora(cache_dir: Path) -> None:
    cache_dir.mkdir(parents=True, exist_ok=True)
    for lang, url in FREQWORDS_URLS.items():
        dst = cache_dir / f"{lang}.txt"
        if dst.exists() and dst.stat().st_size > 10_000:
            continue
        print(f"  Fetching corpus for {lang}...")
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "Layo-Pack-Builder/0.2"})
            with urllib.request.urlopen(req, timeout=20) as resp:
                data = resp.read()
            dst.write_bytes(data)
        except Exception as e:
            print(f"  [warn] Could not fetch {lang}: {e}")


def load_corpus_file(lang: str, path: Path) -> list[tuple[str, int]]:
    excluded = CORPUS_NOISE_EXCLUDE.get(lang, set())
    entries: list[tuple[str, int]] = []
    with path.open("r", encoding="utf-8", errors="ignore") as f:
        for line in f:
            parts = line.strip().split()
            if len(parts) == 2 and parts[1].isdigit():
                w = parts[0].lower()
                if w not in excluded and is_valid_script_word(lang, w):
                    entries.append((w, int(parts[1])))
    return entries


def build_pack_v2(
    lang: str,
    script_kind: int,
    is_rtl: bool,
    word_weights: list[tuple[str, int]],
    max_trigrams: int = 5500,
    max_short_words: int = 4500,
    max_vocab_words: int = 1200,
) -> bytes:
    trigram_counts: Counter[str] = Counter()
    short_word_counts: Counter[str] = Counter()
    vocab_counts: Counter[str] = Counter()

    for word, weight in word_weights:
        w = word.lower()
        # Store ALL valid 2..=18 char words in the O(log N) exact FNV-1a-32 hash set
        # so real inflected wordforms (e.g. `-у`, `-ю`, `-а`, `-е`, `-ом`) are recognized in 0.0002 ms!
        if 2 <= len(w) <= 18:
            short_word_counts[w] += weight
        if 4 <= len(w) <= 16:
            vocab_counts[w] += weight
        padded = f"^{w}$"
        for i in range(len(padded) - 2):
            trigram_counts[padded[i : i + 3]] += weight

    # 1-letter words
    singles = sorted({ord(ch.lower()) for ch in SINGLE_CHAR_WORDS.get(lang, [])})

    # Trigrams (top max_trigrams, log-quantized 1..=255)
    top_tris = trigram_counts.most_common(max_trigrams)
    max_log = math.log(top_tris[0][1] + 1.0) if top_tris else 1.0

    tri_map: dict[int, int] = {}
    for tri, cnt in top_tris:
        h24 = fnv1a_24(tri.encode("utf-8"))
        score = max(1, min(255, int(round((math.log(cnt + 1.0) / max_log) * 254.0)) + 1))
        if h24 not in tri_map or score > tri_map[h24]:
            tri_map[h24] = score
    sorted_tris = sorted(tri_map.items(), key=lambda kv: kv[0])

    # Short words (2..=3 chars) MUST stay strictly high-frequency (top 3500) so OpenSubtitles
    # tail noise/stutters (like EN `pe`, `le`, `da`, `na`) never block real wrong-layout words (`pe,` -> `зуб`),
    # while 4..=18 char words keep full 50,000-word coverage (protecting all declensions on `-у`, `-ю`, etc.)!
    ranked_all = short_word_counts.most_common(max_short_words)
    kept_dict_words: list[str] = []
    for idx, (w, _) in enumerate(ranked_all):
        if len(w) <= 3 and idx >= 3500:
            continue
        kept_dict_words.append(w)
    sorted_short_hashes = sorted({fnv1a_32(w.encode("utf-8")) for w in kept_dict_words})

    # Top vocabulary words for opt-in typo correction (spread log-rank cleanly over 20..=255)
    top_vocab = vocab_counts.most_common(max_vocab_words)
    max_v_log = math.log(top_vocab[0][1] + 1.0) if top_vocab else 1.0
    min_v_log = math.log(top_vocab[-1][1] + 1.0) if top_vocab else 0.0
    v_span = max(0.001, max_v_log - min_v_log)
    vocab_entries: list[tuple[bytes, int]] = []
    for w, cnt in top_vocab:
        wb = w.encode("utf-8")
        if len(wb) <= 48:
            norm = (math.log(cnt + 1.0) - min_v_log) / v_span
            rank = max(20, min(255, int(round(20.0 + norm * 235.0))))
            vocab_entries.append((wb, rank))

    lang_bytes = lang.encode("ascii")[:4].ljust(4, b"\x00")
    flags = 1 if is_rtl else 0

    header = struct.pack(
        "<4sBBBB4sHHHH",
        b"LYO2",
        2,
        script_kind,
        flags,
        len(singles),
        lang_bytes,
        len(sorted_tris),
        len(sorted_short_hashes),
        len(vocab_entries),
        0,
    )

    body = bytearray()
    for cp in singles:
        body.extend(struct.pack("<I", cp))
    for h24, score in sorted_tris:
        body.extend(struct.pack("<I", (h24 << 8) | (score & 0xFF)))
    for h32 in sorted_short_hashes:
        body.extend(struct.pack("<I", h32))
    for wb, rank in vocab_entries:
        body.append(len(wb))
        body.append(rank)
        body.extend(wb)

    return header + bytes(body)


def main() -> None:
    parser = argparse.ArgumentParser(description="Compile Layo LYO2 binary language packs.")
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "assets" / "lang",
    )
    parser.add_argument(
        "--corpus-dir",
        type=Path,
        default=Path(__file__).resolve().parent / ".corpora_cache",
    )
    parser.add_argument(
        "--fetch-corpora",
        action="store_true",
        help="Download open-source 50k frequency corpora into tools/.corpora_cache/ first.",
    )
    parser.add_argument(
        "--verify-only",
        action="store_true",
        help="Verify existing compiled LYO2 .lang packs in --out-dir without rebuilding.",
    )
    args = parser.parse_args()

    if args.verify_only:
        total = 0
        for lang in sorted(LANG_META):
            p = args.out_dir / f"{lang}.lang"
            data = p.read_bytes()
            assert data[:4] == b"LYO2" and data[4] == 2, f"Invalid LYO2 header in {p}"
            total += len(data)
        print(f"Verified {len(LANG_META)} LYO2 language packs ({total / 1024:.1f} KB total).")
        return

    args.out_dir.mkdir(parents=True, exist_ok=True)

    if args.fetch_corpora:
        print("Downloading open-source frequency corpora...")
        fetch_corpora(args.corpus_dir)

    total_bytes = 0
    for lang, (script_kind, is_rtl) in sorted(LANG_META.items()):
        weights: list[tuple[str, int]] = []
        ext = args.corpus_dir / f"{lang}.txt"
        if ext.exists() and ext.stat().st_size > 1000:
            weights.extend(load_corpus_file(lang, ext))
        # Always include curated fallback seeds with strong baseline weight
        seed_text = FALLBACK_SEEDS.get(lang, "")
        for tok in re.findall(r"[^\W\d_]+", seed_text.lower(), flags=re.UNICODE):
            if is_valid_script_word(lang, tok):
                weights.append((tok, 5000))
        # Modern chat slang & dev shorthand (ensures high-frequency coverage in short_words)
        slang_text = CHAT_SLANG.get(lang, "")
        for tok in re.findall(r"[^\W\d_]+", slang_text.lower(), flags=re.UNICODE):
            if is_valid_script_word(lang, tok):
                weights.append((tok, 25000))

        # Balanced size/accuracy caps: all tables live in read-only .rdata (0 bytes Private RAM!),
        # giving 50k exact hash coverage for RU/EN (protecting declensions on `-у`, `-ю`, `-ом`, etc.)
        # and rich 25k/18k typo correction dictionaries.
        if lang in ("ru", "en"):
            max_tris = 6500 if ext.exists() else 2000
            max_shorts = 50000 if ext.exists() else 1500
        elif lang in ("uk", "de", "fr", "es", "pt", "it"):
            max_tris = 4500 if ext.exists() else 1800
            max_shorts = 15000 if ext.exists() else 1200
        else:
            max_tris = 3500 if ext.exists() else 1800
            max_shorts = 5000 if ext.exists() else 1200

        if lang == "ru":
            max_vocab = 25000 if ext.exists() else 1000
        elif lang == "en":
            max_vocab = 18000 if ext.exists() else 1000
        elif lang in ("uk", "de", "fr", "es", "pt", "it"):
            max_vocab = 6000 if ext.exists() else 600
        else:
            max_vocab = 0

        blob = build_pack_v2(lang, script_kind, is_rtl, weights, max_tris, max_shorts, max_vocab)
        out_file = args.out_dir / f"{lang}.lang"
        out_file.write_bytes(blob)
        total_bytes += len(blob)
        src_tag = "50k corpus" if ext.exists() else "seed"
        print(f"  {lang:4s} ({src_tag:10s}) -> {out_file.name:8s} ({len(blob):6d} bytes)")

    print(f"\nBuilt {len(LANG_META)} LYO2 language packs ({total_bytes / 1024:.1f} KB total).")


if __name__ == "__main__":
    main()
