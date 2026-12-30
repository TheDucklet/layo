#!/usr/bin/env python3
"""
Layo Offline Language Pack Compiler (`LYO1` binary format, ~15-32 KB per language).

Generates compact, zero-copy binary `.lang` files in `assets/lang/` for 22+ languages.
Works 100% offline using built-in curated frequency vocabularies and prose corpora,
and optionally ingests external frequency lists via `--corpus-dir <dir>` (e.g. FrequencyWords
or Leipzig Corpora where each file is `<lang>.txt` with `word count` or plain text).

Binary Format (`LYO1`, little-endian):
  Header (16 bytes):
    [0..4]   magic            = b"LYO1"
    [4]      version          = 1
    [5]      script_kind      = 0 (Alphabetic) | 1 (Hangul) | 2 (ImePinyin) | 3 (ImeRomaji)
    [6]      flags            = bit 0: is_rtl
    [7]      reserved         = 0
    [8..12]  lang_code        = ASCII, null-padded (e.g. b"ru\\x00\\x00")
    [12..14] trigram_count    = u16 LE
    [14..16] short_word_count = u16 LE
  Trigrams (trigram_count * 4 bytes, sorted ascending by hash24):
    u32 LE = (fnv1a_24(trigram_utf8) << 8) | quantized_score_u8 (1..=255)
  Short Words (short_word_count * 4 bytes, sorted ascending):
    u32 LE = fnv1a_32(word_lower_utf8)
"""

import argparse
import math
import os
import re
import struct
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


# Curated high-frequency seed corpora & short words for 22 languages.
# Rich enough for accurate trigram distributions and short-word protection out of the box.
SEED_CORPORA = {
    "en": (0, False, """
        the be to of and a in that have i it for not on with he as you do at this but his by from
        they we say her she or an will my one all would there their what so up out if about who get
        which go me when make can like time no just him know take people into year your good some
        could them see other than then now look only come its over think also back after use two how
        our work first well way even new want because any these give day most us hello world thanks
        thank please sorry yes okay ok sure maybe great awesome nice cool fine right left help need
        today tomorrow yesterday morning evening night week month year friend family home house room
        computer keyboard language switch layout window screen system program software code project
        message chat email file folder document open close save delete copy paste search find check
        start stop pause resume settings config options update version release download install run
        write read send receive typing typed word words sentence text letter letters character
        change replace undo cancel confirm apply test working works done ready wait loading error
        problem issue fixed solution idea thought question answer explain understand remember forget
        love life music video game movie book food water coffee tea weather sun rain snow city street
        car train plane travel money price shop buy sell order pay free fast quick slow small big
        large little short long high low light dark color white black red blue green yellow
        should must might never always often sometimes usually really very much many few every
        something anything nothing everything someone anyone everyone somewhere anywhere everywhere
        between through during before without against around under above below inside outside
        actually probably definitely basically literally honestly seriously obviously simply
        meeting call schedule calendar task plan note list team office remote laptop phone
        browser tab link page site server database network cloud security privacy local offline
        memory speed performance lightweight native cross platform windows linux macos
    """),
    "ru": (0, False, """
        и в не на я быть он с что а по это она этот к но они мы как из у который то за свой что весь
        год от так о для ты же все тот мочь человек такой его сказать только или еще бы себя один
        как уже до время если сам когда другой вот говорить наш мой знать стать при чтобы дело жизнь
        кто первый очень два день ее новый рука даже во со раз где там под можно ну какой после их
        работа без самый потом надо хотеть ли слово идти большой должен место иметь ничто привет
        приветик здравствуй здравствуйте пока спасибо пожалуйста извини извините простите ладно хорошо
        отлично супер круто классно нормально понятно ясно конечно точно правда действительно наверное
        может возможно кажется думаю знаю помню забыл хочу могу нужно надо важно интересно красиво
        быстро медленно много мало часто редко всегда никогда иногда обычно просто сложно легко трудно
        сегодня завтра вчера утром вечером ночью сейчас потом скоро давно недавно неделя месяц год
        дом квартира комната улица город страна мир семья мама папа брат сестра друг подруга люди
        компьютер ноутбук клавиатура раскладка язык программа приложение система окно экран кнопка
        файл папка документ текст слово буква строка сообщение чат письмо почта ссылка сайт браузер
        поиск найти открыть закрыть сохранить удалить копировать вставить изменить исправить отменить
        переключить переключение перевод транслит настройки конфиг опции версия релиз скачать установить
        запустить остановить пауза тест проверка ошибка проблема задача решение идея вопрос ответ
        люблю любить люблю любишь любит любим любовь жизнь счастье радость музыка кино фильм игра
        книга еда вода кофе чай погода солнце дождь снег ветер тепло холодно машина дорога путь
        деньги цена магазин купить продать заказ оплата бесплатно подарок праздник работа офис
        проект код разработчик программист сервер база данных память скорость производительность
        безопасность приватность локально офлайн уведомление индикатор вход выход вверх вниз право лево
        жёлтый зелёный красный синий белый чёрный серый большой маленький длинный короткий высокий
        низкий старый новый молодой добрый злой умный глупый сильный слабый чистый грязный
        делать сделать писать написать читать прочитать смотреть посмотреть слушать услышать
        видеть увидеть слышать думать подумать решать решить помогать помочь работать поработать
        ждать подождать искать найти брать взять давать дать идти пойти ехать поехать лететь
        жить житьё быть бывает есть нет да ага угу ой эй эх ого вау блин черт ёлка ёж ещё жжёт
        подъезд объём объект субъект объявление разъяснение съезд съесть въезд отъезд
        жизнь живой женщина ждать желание жёсткий журнал жук жутко жалко жарко жалоба
        эхо экран этаж этот эта эти это энергия эмоция экзамен элемент эффект эра
        большой больше быстрее буква бумага буду будет будем будете будут быстрый белый берег
        юг южный юмор юноша юрист уют уютный люблю знаю думаю делаю вижу слышу хочу могу
        хлеб холод хороший хорошо хотеть хватит характер химия хитрый ход ходить хозяин храм
        щенок щука щит щётка щедрый площадь помощь вещь ночь дочь речь печь мышь тишь
        цапля цвет цветок цель цена центр цифра цирк цитата целый цыплёнок
        час часто часть честный человек через чёрный четверг число читать чувство чудо чуть
        шаг шанс шар шапка шкаф школа шум шутка широкий шить шестой шерсть шёпот
    """),
    "uk": (0, False, """
        і в на не що з до це він вона вони ми ви ти я та а але як за по від для про при без над під
        щоб коли якщо тому дуже ще вже тільки лише також або чи ні так привіт вітаю дякую будь ласка
        вибачте добре чудово гарно красиво швидко легко складно сьогодні завтра вчора зараз потім
        людина люди друг родина дім місто країна світ час день ніч ранок вечір тиждень місяць рік
        робота справа життя слово мова розкладка клавіатура програма вікно екран файл папка текст
        повідомлення лист пошта сайт пошук відкрити закрити зберегти видалити змінити виправити
        скасувати перемкнути налаштування версія завантажити встановити запустити перевірка помилка
        питання відповідь думка ідея кохання любов щастя музика кіно книга їжа вода кава чай
        погода сонце дощ сніг гроші ціна магазин купити безкоштовно вхід вихід їжак їхати їсти
        європа єдність єдиний який яка яке які цього цієї цьому її його їхній наш ваш свій
        робити зробити писати написати читати прочитати знати думати бачити чути хотіти могти
        потрібно треба можна неможливо завжди ніколи іноді часто рідко багато мало великий малий
        новий старий добрий поганий сильний слабкий теплий холодний білий чорний червоний синій
        зелений жовтий світлий темний правий лівий перший другий третій останній головний
    """),
    "be": (0, False, """
        і ў на не што з да гэта ён яна яны мы вы ты я ды а але як за па ад для пра пры без над пад
        каб калі калісьці таму вельмі яшчэ ўжо толькі таксама або ці не так прывітанне дзякуй
        калі ласка прабачце добра выдатна прыгожа хутка лёгка складана сёння заўтра ўчора зараз потым
        чалавек людзі сябар сям'я дом горад краіна свет час дзень ноч раніца вечар тыдзень месяц год
        праца справа жыццё слова мова раскладка клавіятура праграма акно экран файл папка тэкст
        паведамленне ліст пошта сайт пошук адкрыць закрыць захаваць выдаліць змяніць выправіць
        адмяніць пераключыць налады версія спампаваць усталяваць запусціць праверка памылка
        пытанне адказ думка ідэя каханне шчасце музыка кіно кніга ежа вада кава гарбата надвор'е
        сонца дождж снег грошы цана крама купіць бясплатна ўваход выхад рабіць пісаць чытаць ведаць
        думаць бачыць чуць хацець магчы трэба можна заўсёды ніколі часта шмат мала вялікі малы
    """),
    "bg": (0, False, """
        и в на не да се е за с от по че до като при без след преди над под защо кога къде кой как
        какво този тази това тези онзи аз ти той тя то ние вие те мой твой наш ваш много малко добре
        зле бързо бавно лесно трудно днес утре вчера сега после скоро винаги никога често понякога
        здравей здравейте благодаря моля извинете чао довиждане човек хора приятел семейство дом град
        държава свят време ден нощ сутрин вечер седмица месец година работа живот дума език клавиатура
        програма прозорец екран файл папка текст съобщение писмо търсене отвори затвори запази изтрий
        промени поправи отмени настройки версия изтегли инсталирай стартирай грешка въпрос отговор
        любов щастие музика филм книга храна вода кафе чай време слънце дъжд сняг пари цена магазин
        правя пиша чета знам мисля виждам чувам искам мога трябва може голям малък нов стар добър
    """),
    "sr": (0, False, """
        и у на не да се је за с са од по што до као при без после пре над под зашто када где ко како
        овај ова ово ови ја ти он она оно ми ви они мој твој наш ваш много мало добро лоше брзо споро
        лако тешко данас сутра јуче сад после ускоро увек никад често понекад здраво поздрав хвала
        молим извините човек људи пријатељ породица кућа град држава свет време дан ноћ јутро вече
        недеља месец година посао живот реч језик тастатура програм прозор екран фајл текст порука
        писмо претрага отвори затвори сачувај обриши промени исправи откажи подешавања верзија грешка
        питање одговор љубав срећа музика филм књига храна вода кафа чај сунце киша снег новац цена
        радим пишем читам знам мислим видим чујем желим могу треба велики мали нови стари добар љубав
    """),
    "kk": (0, False, """
        және мен сен ол біз сіз олар бұл сол осы не кім қайда қашан қалай неге үшін туралы дейін
        кейін бірге қарсы өте көп аз жақсы жаман жылдам баяу оңай қиын бүгін ертең кеше қазір
        әрқашан ешқашан жиі кейде сәлем сәлеметсіз рахмет өтінемін кешіріңіз адам адамдар дос отбасы
        үй қала ел әлем уақыт күн түн таң кеш апта ай жыл жұмыс өмір сөз тіл пернетақта бағдарлама
        терезе экран файл мәтін хабарлама хат іздеу ашу жабу сақтау өшіру өзгерту түзету баптаулар
        нұсқа жүктеу орнату іске қосу қате сұрақ жауап махаббат бақыт музыка кино кітап тамақ су
        шай ауа райы күн жаңбыр қар ақша баға дүкен үлкен кіші жаңа ескі жақсы жазу оқу білу ойлау
    """),
    "de": (0, False, """
        der die das und in zu den von nicht mit sich des auf für ist im dem ein eine als auch es an
        werden aus er hat dass sie nach wird bei einer um am sind noch wie einem über einen so zum
        war haben nur oder aber vor zur bis mehr durch man sein wurde sei in pro ich du wir ihr sie
        hallo tschüss danke bitte entschuldigung ja nein gut super toll schön schnell langsam einfach
        schwer heute morgen gestern jetzt später bald immer nie oft manchmal wirklich sehr viel wenig
        mensch leute freund familie haus wohnung stadt land welt zeit tag nacht woche monat jahr
        arbeit leben wort sprache tastatur belegung programm fenster bildschirm datei ordner text
        nachricht brief suche öffnen schließen speichern löschen ändern korrigieren rückgängig
        einstellungen version herunterladen installieren starten fehler frage antwort liebe glück
        musik film buch essen wasser kaffee tee wetter sonne regen schnee geld preis laden kaufen
        machen schreiben lesen wissen denken sehen hören wollen können müssen sollen dürfen mögen
        groß klein neu alt jung stark schwach warm kalt weiß schwarz rot blau grün gelb hell dunkel
        über für können möchten müssen dürfen würde hätte wäre größer schöner später frühstück
        straße heiß weiß fuß maß gruß spaß draußen schließen heißen müssen wissen lassen vergessen
        zusammen zurück zwischen während gegen ohne unter neben hinter wieder weiter schon endlich
    """),
    "fr": (0, False, """
        le la les de des du un une et est en à au aux dans que qui pour pas sur par avec tout plus
        son sa ses se ce cette ces mais ou où ne ni nous vous ils elles je tu il elle on être avoir
        faire dire pouvoir aller voir savoir vouloir venir devoir prendre trouver donner parler aimer
        bonjour salut merci pardon désolé oui non bien super génial beau vite lent facile difficile
        aujourd'hui demain hier maintenant bientôt toujours jamais souvent parfois vraiment très
        beaucoup peu homme femme gens ami famille maison ville pays monde temps jour nuit matin soir
        semaine mois année travail vie mot langue clavier disposition programme fenêtre écran fichier
        dossier texte message lettre recherche ouvrir fermer enregistrer supprimer modifier corriger
        annuler paramètres version télécharger installer démarrer erreur question réponse amour
        bonheur musique film livre nourriture eau café thé météo soleil pluie neige argent prix
        magasin acheter grand petit nouveau vieux bon mauvais fort faible chaud froid blanc noir
        rouge bleu vert jaune clair sombre être été déjà voilà grâce tête fenêtre fête forêt même
        français garçon leçon reçu façon ça çà où là ici aussi encore alors donc enfin peut-être
    """),
    "es": (0, False, """
        el la los las de del un una unos unas y o pero que en a por para con sin sobre entre hasta
        desde hacia como cuando donde quien cual este esta esto estos ese esa eso aquel ser estar
        haber tener hacer poder decir ir ver dar saber querer llegar pasar deber poner parecer quedar
        creer hablar llevar dejar seguir encontrar llamar venir pensar salir volver tomar conocer vivir
        hola adiós gracias por favor perdón lo siento sí no bien bueno malo grande pequeño nuevo viejo
        rápido lento fácil difícil hoy mañana ayer ahora luego pronto siempre nunca a veces mucho poco
        muy más menos tan tanto persona gente amigo familia casa ciudad país mundo tiempo día noche
        semana mes año trabajo vida palabra idioma teclado distribución programa ventana pantalla
        archivo carpeta texto mensaje correo búsqueda abrir cerrar guardar borrar cambiar corregir
        deshacer configuración versión descargar instalar iniciar error pregunta respuesta amor
        felicidad música película libro comida agua café té clima sol lluvia nieve dinero precio
        tienda comprar español niño año mañana sueño pequeño diseño señal baño montaña compañero
        también después además aquí allí así todavía aún solo sólo porque qué cómo dónde cuándo quién
    """),
    "pt": (0, False, """
        o a os as de do da dos das em no na nos nas um uma uns umas e ou mas que para por com sem
        sobre entre até desde como quando onde quem qual este esta isto esse essa isso aquele ser estar
        ter haver fazer poder dizer ir ver dar saber querer chegar passar dever pôr parecer ficar
        crer falar levar deixar seguir encontrar chamar vir pensar sair voltar tomar conhecer viver
        olá tchau obrigado obrigada por favor desculpa sim não bem bom mau grande pequeno novo velho
        rápido lento fácil difícil hoje amanhã ontem agora depois logo sempre nunca às vezes muito
        pouco mais menos pessoa gente amigo família casa cidade país mundo tempo dia noite semana mês
        ano trabalho vida palavra idioma teclado programa janela tela arquivo pasta texto mensagem
        busca abrir fechar salvar apagar mudar corrigir desfazer configurações versão baixar instalar
        erro pergunta resposta amor felicidade música filme livro comida água café chá sol chuva neve
        dinheiro preço loja comprar português ação coração informação solução atenção condição nação
        também depois além aqui ali assim ainda só porque você vocês nós eles elas meu minha seu sua
    """),
    "it": (0, False, """
        il lo la i gli le di del dello della dei degli delle a al allo alla ai agli alle da dal in
        nel con su sul per tra fra un uno una e o ma che chi cui come quando dove perché questo
        questa questi queste quello quella essere avere fare dire potere andare vedere sapere volere
        venire dovere prendere trovare dare parlare amare ciao salve grazie prego scusa sì no bene
        male grande piccolo nuovo vecchio veloce lento facile difficile oggi domani ieri ora adesso
        dopo presto sempre mai spesso a volte molto poco più meno persona gente amico famiglia casa
        città paese mondo tempo giorno notte settimana mese anno lavoro vita parola lingua tastiera
        programma finestra schermo file cartella testo messaggio ricerca aprire chiudere salvare
        eliminare cambiare correggere annullare impostazioni versione scaricare installare errore
        domanda risposta amore felicità musica film libro cibo acqua caffè tè sole pioggia neve
        soldi prezzo negozio comprare italiano città perché poiché cioè più già può è sono siamo siete
    """),
    "pl": (0, False, """
        i w z na do nie się że o to a jak za od po przez dla przy bez nad pod przed po co kto gdzie
        kiedy dlaczego jak ten ta to ci te ja ty on ona ono my wy oni one mój twój nasz wasz być mieć
        móc chcieć wiedzieć robić mówić widzieć słyszeć myśleć pisać czytać iść jechać dać wziąć
        cześć dzień dobry dziękuję proszę przepraszam tak nie dobrze źle szybko wolno łatwo trudno
        dzisiaj jutro wczoraj teraz potem wkrótce zawsze nigdy często czasami bardzo dużo mało człowiek
        ludzie przyjaciel rodzina dom miasto kraj świat czas dzień noc tydzień miesiąc rok praca życie
        słowo język klawiatura układ program okno ekran plik folder tekst wiadomość wyszukiwanie
        otwórz zamknij zapisz usuń zmień popraw cofnij ustawienia wersja pobierz zainstaluj błąd
        pytanie odpowiedź miłość szczęście muzyka film książka jedzenie woda kawa herbata słońce deszcz
        śnieg pieniądze cena sklep kupić duży mały nowy stary dobry zły żółć gęśla jaźń źródło środa
        święto ćwiczenie szczęście książka mężczyzna kobieta dziecko szkoła ulica samochód pociąg
    """),
    "cs": (0, False, """
        a v na se je to že s z do o pro po za od u k při bez nad pod před jak co kdo kde kdy proč
        tento tato toto já ty on ona ono my vy oni můj tvůj náš váš být mít moci chtít vědět dělat
        říkat vidět slyšet myslet psát číst jít jet dát vzít ahoj dobrý den děkuji prosím promiňte
        ano ne dobře špatně rychle pomalu snadno těžko dnes zítra včera teď potom brzy vždy nikdy
        často někdy velmi hodně málo člověk lidé přítel rodina dům město země svět čas den noc týden
        měsíc rok práce život slovo jazyk klávesnice program okno obrazovka soubor složka text zpráva
        hledat otevřít zavřít uložit smazat změnit opravit zpět nastavení verze stáhnout nainstalovat
        chyba otázka odpověď láska štěstí hudba film kniha jídlo voda káva čaj slunce déšť sníh
        peníze cena obchod koupit velký malý nový starý dobrý špatný příliš žluťoučký kůň úpěl ďábelské
    """),
    "tr": (0, False, """
        ve bir bu da de için ile ne mi mı mu mü ama fakat ancak veya ya da çok daha en gibi kadar
        göre sonra önce şimdi bugün yarın dün her hiç hep bazen sık sık ben sen o biz siz onlar benim
        senin onun bizim sizin merhaba selam teşekkürler lütfen özür dilerim evet hayır iyi kötü büyük
        küçük yeni eski hızlı yavaş kolay zor insan insanlar arkadaş aile ev şehir ülke dünya zaman
        gün gece sabah akşam hafta ay yıl iş hayat kelime dil klavye program pencere ekran dosya
        klasör metin mesaj arama aç kapat kaydet sil değiştir düzelt geri al ayarlar sürüm indir kur
        hata soru cevap aşk mutluluk müzik film kitap yemek su kahve çay güneş yağmur kar para fiyat
        mağaza satın al yapmak yazmak okumak bilmek düşünmek görmek duymak istemek gelmek gitmek
        çünkü değil olduğu olan olarak güzel çağrı öğrenci öğretmen güneş ışık yağmur ağaç çiçek
    """),
    "nl": (0, False, """
        de het een en van in is dat op te voor met niet zijn aan er maar om dan als bij ook nog wel
        kan naar uit door over tot onder tegen zonder tussen tijdens ik jij hij zij wij jullie mijn
        jouw zijn haar ons hallo doei bedankt alsjeblieft sorry ja nee goed slecht groot klein nieuw
        oud snel langzaam makkelijk moeilijk vandaag morgen gisteren nu straks altijd nooit vaak soms
        erg veel weinig mens mensen vriend familie huis stad land wereld tijd dag nacht week maand
        jaar werk leven woord taal toetsenbord programma venster scherm bestand map tekst bericht
        zoeken openen sluiten opslaan verwijderen wijzigen corrigeren ongedaan instellingen versie
        downloaden installeren fout vraag antwoord liefde geluk muziek film boek eten water koffie
        thee zon regen sneeuw geld prijs winkel kopen maken schrijven lezen weten denken zien horen
    """),
    "sv": (0, False, """
        och i att det som en på är av för med till den har de inte om ett men var jag hon han vi ni
        min din sin vår från vid ut upp in över under efter före genom mellan utan mot hej tack
        förlåt snälla ja nej bra dålig stor liten ny gammal snabb långsam lätt svår idag imorgon igår
        nu snart alltid aldrig ofta ibland mycket lite människa människor vän familj hus stad land
        värld tid dag natt vecka månad år arbete liv ord språk tangentbord program fönster skärm fil
        mapp text meddelande söka öppna stänga spara ta bort ändra rätta ångra inställningar version
        ladda ner installera fel fråga svar kärlek lycka musik film bok mat vatten kaffe te sol regn
        snö pengar pris butik köpa göra skriva läsa veta tänka se höra vilja kunna måste åka äta öga
    """),
    "ar": (0, True, """
        في من على إلى عن مع هذا هذه ذلك تلك التي الذي الذين ما لا لم لن إن أن كان كانت يكون تكون
        هو هي هم هن أنا أنت أنتم نحن كل بعض غير بين تحت فوق أمام خلف قبل بعد منذ حتى أو أم لكن ثم
        مرحبا سلام السلام عليكم أهلا شكرا عفوا من فضلك آسف نعم لا جيد ممتاز جميل سريع بطيء سهل صعب
        اليوم غدا أمس الآن قريبا دائما أبدا غالبا أحيانا جدا كثير قليل إنسان ناس صديق عائلة بيت منزل
        مدينة بلد عالم وقت يوم ليل صباح مساء أسبوع شهر سنة عمل حياة كلمة لغة لوحة مفاتيح برنامج نافذة
        شاشة ملف مجلد نص رسالة بريد بحث فتح إغلاق حفظ حذف تغيير تصحيح تراجع إعدادات إصدار تحميل تثبيت
        خطأ سؤال جواب حب سعادة موسيقى فيلم كتاب طعام ماء قهوة شاي طقس شمس مطر ثلج مال سعر متجر شراء
        فعل كتب قرأ عرف فكر رأى سمع أراد استطاع يجب يمكن كبير صغير جديد قديم قوي ضعيف حار بارد أبيض
        أسود أحمر أزرق أخضر أصفر والله إن شاء الله الحمد لله صباح الخير مساء الخير كيف حالك بخير
    """),
    "he": (0, True, """
        של את על עם אל מן כי אם או אבל גם לא כן זה זאת אלה הוא היא הם הן אני אתה את אנחנו אתם
        כל חלק בין תחת מעל לפני אחרי עד אז רק עוד כבר ממש מאוד הרבה מעט שלום היי תודה בבקשה סליחה
        טוב מצוין יפה מהר לאט קל קשה היום מחר אתמול עכשיו אחר כך תמיד אף פעם לפעמים אדם אנשים
        חבר משפחה בית עיר מדינה עולם זמן יום לילה בוקר ערב שבוע חודש שנה עבודה חיים מילה שפה
        מקלדת תוכנה חלון מסך קובץ תיקייה טקסט הודעה מייל חיפוש פתח סגור שמור מחק שנה תקן בטל
        הגדרות גרסה הורדה התקנה שגיאה שאלה תשובה אהבה אושר מוזיקה סרט ספר אוכל מים קפה תה שמש
        גשם שלג כסף מחיר חנות לקנות לעשות לכתוב לקרוא לדעת לחשוב לראות לשמוע לרצות יכול צריך
        גדול קטן חדש ישן חזק חלש חם קר לבן שחור אדום כחול ירוק צהוב בוקר טוב ערב טוב מה נשמע
    """),
    "fa": (0, True, """
        در به از که این آن را با برای بر تا یا اما ولی هم نه بله است هست بود شد شود می من تو او ما
        شما آنها خود همه بعضی بین زیر روی پیش پس قبل بعد خیلی زیاد کم خوب بد بزرگ کوچک جدید قدیم
        سریع آهسته آسان سخت سلام درود ممنون متشکرم لطفا ببخشید امروز فردا دیروز الان همیشه هرگز گاهی
        انسان مردم دوست خانواده خانه شهر کشور جهان زمان روز شب صبح عصر هفته ماه سال کار زندگی کلمه
        زبان صفحه کلید برنامه پنجره فایل متن پیام جستجو باز بستن ذخیره حذف تغییر اصلاح تنظیمات نسخه
        دانلود نصب خطا سوال جواب عشق شادی موسیقی فیلم کتاب غذا آب قهوه چای آفتاب باران برف پول قیمت
        خرید کردن نوشتن خواندن دانستن فکر دیدن شنیدن خواستن توانستن باید چطور چقدر کجا کی چرا
    """),
    "el": (0, False, """
        και το τη τα του της των τον την σε με για από ότι πως να δεν μην είναι ήταν θα αν όταν ενώ
        αλλά ή που αυτός αυτή αυτό αυτοί εγώ εσύ εμείς εσείς μου σου του μας σας πολύ λίγο καλά κακά
        γρήγορα αργά εύκολα δύσκολα σήμερα αύριο χθες τώρα μετά πάντα ποτέ συχνά μερικές φορές γεια
        καλημέρα καλησπέρα ευχαριστώ παρακαλώ συγγνώμη ναι όχι άνθρωπος φίλος οικογένεια σπίτι πόλη
        χώρα κόσμος χρόνος μέρα νύχτα εβδομάδα μήνας έτος δουλειά ζωή λέξη γλώσσα πληκτρολόγιο
        πρόγραμμα παράθυρο οθόνη αρχείο φάκελος κείμενο μήνυμα αναζήτηση άνοιγμα κλείσιμο αποθήκευση
        διαγραφή αλλαγή διόρθωση αναίρεση ρυθμίσεις έκδοση λήψη εγκατάσταση σφάλμα ερώτηση απάντηση
        αγάπη ευτυχία μουσική ταινία βιβλίο φαγητό νερό καφές τσάι ήλιος βροχή χιόνι χρήματα τιμή
        μεγάλος μικρός νέος παλιός καλός κακός κάνω γράφω διαβάζω ξέρω σκέφτομαι βλέπω ακούω θέλω
    """),
    "hy": (0, False, """
        և ու է են էր եմ ես ենք եք որ թե բայց կամ իսկ մեջ վրա համար հետ առանց մասին մինչև հետո առաջ
        շատ քիչ լավ վատ մեծ փոքր նոր հին արագ դանդաղ հեշտ դժվար այսօր վաղը երեկ հիմա միշտ երբեք
        բարև ողջույն շնորհակալություն խնդրեմ ներողություն այո ոչ մարդ ընկեր ընտանիք տուն քաղաք երկիր
        աշխարհ ժամանակ օր գիշեր շաբաթ ամիս տարի աշխատանք կյանք բառ լեզու ստեղնաշար ծրագիր պատուհան
        էկրան ֆայլ տեքստ հաղորդագրություն որոնում բացել փակել պահպանել ջնջել փոխել ուղղել կարգավորումներ
        սխալ հարց պատասխան սեր երջանկություն երաժշտություն գիրք ջուր սուրճ թեյ արև անձրև ձյուն
    """),
    "ka": (0, False, """
        და არ რომ ეს ის მე შენ ჩვენ თქვენ ისინი ჩემი შენი მისი ჩვენი თუ მაგრამ ან კიდევ უკვე
        ძალიან ბევრი ცოტა კარგი ცუდი დიდი პატარა ახალი ძველი სწრაფი ნელი ადვილი რთული დღეს ხვალ
        გუშინ ახლა ყოველთვის არასდროს გამარჯობა მადლობა გთხოვთ ბოდიში დიახ არა ადამიანი მეგობარი
        ოჯახი სახლი ქალაქი ქვეყანა მსოფლიო დრო დღე ღამე კვირა თვე წელი სამუშაო ცხოვრება სიტყვა ენა
        კლავიატურა პროგრამა ფანჯარა ეკრანი ფაილი ტექსტი შეტყობინება ძებნა გახსნა დახურვა შენახვა
        წაშლა შეცვლა გასწორება პარამეტრები ვერსია შეცდომა კითხვა პასუხი სიყვარული მუსიკა წიგნი წყალი
    """),
    "th": (0, False, """
        และ ที่ ใน ของ เป็น มี ไม่ ได้ จะ ให้ มา ไป ทำ อยู่ กับ จาก เพื่อ หรือ แต่ ก็ คือ นี้ นั้น
        ผม ฉัน คุณ เขา เรา พวกเขา สวัสดี ขอบคุณ ขอโทษ ใช่ ไม่ใช่ ดี มาก น้อย ใหญ่ เล็ก ใหม่ เก่า เร็ว
        ช้า ง่าย ยาก วันนี้ พรุ่งนี้ เมื่อวาน ตอนนี้ เสมอ ไม่เคย คน เพื่อน ครอบครัว บ้าน เมือง ประเทศ
        โลก เวลา วัน คืน สัปดาห์ เดือน ปี งาน ชีวิต คำ ภาษา แป้นพิมพ์ โปรแกรม หน้าต่าง หน้าจอ ไฟล์
        ข้อความ ค้นหา เปิด ปิด บันทึก ลบ เปลี่ยน แก้ไข ตั้งค่า เวอร์ชัน ดาวน์โหลด ติดตั้ง ข้อผิดพลาด
        คำถาม คำตอบ ความรัก ความสุข เพลง หนัง หนังสือ อาหาร น้ำ กาแฟ ชา แดด ฝน เงิน ราคา ซื้อ
    """),
    "ko": (1, False, """
        안녕 안녕하세요 감사 감사합니다 고마워 고맙습니다 죄송 죄송합니다 미안 미안해 네 아니요
        좋아 좋아요 싫어 사랑 사랑해 행복 시간 오늘 내일 어제 지금 나중에 항상 가끔 자주 정말 진짜
        매우 많이 조금 사람 친구 가족 집 도시 나라 세계 하루 아침 저녁 밤 주 달 년 일 생활 말 언어
        키보드 자판 프로그램 창 화면 파일 폴더 텍스트 메시지 메일 검색 열기 닫기 저장 삭제 변경 수정
        취소 설정 버전 다운로드 설치 시작 정지 오류 문제 질문 답변 음악 영화 책 음식 물 커피 차 날씨
        해 비 눈 돈 가격 가게 사다 하다 쓰다 읽다 알다 생각 보다 듣다 원하다 할수있다 크다 작다 새롭다
    """),
}


def extract_words(text: str) -> list[str]:
    words = []
    for tok in re.findall(r"[^\W\d_]+", text.lower(), flags=re.UNICODE):
        if 2 <= len(tok) <= 32:
            words.append(tok)
    return words


def load_external_corpus(path: Path) -> list[tuple[str, int]]:
    """Load either `word count` frequency list or raw plain text."""
    entries: list[tuple[str, int]] = []
    with path.open("r", encoding="utf-8", errors="ignore") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            parts = line.split()
            if len(parts) == 2 and parts[1].isdigit():
                w = parts[0].lower()
                if 2 <= len(w) <= 32 and w.isalpha():
                    entries.append((w, int(parts[1])))
            else:
                for w in extract_words(line):
                    entries.append((w, 1))
    return entries


def build_pack(
    lang: str,
    script_kind: int,
    is_rtl: bool,
    word_weights: list[tuple[str, int]],
    max_trigrams: int = 5500,
    max_short_words: int = 2500,
) -> bytes:
    trigram_counts: Counter[str] = Counter()
    short_word_counts: Counter[str] = Counter()

    for word, weight in word_weights:
        w = word.lower()
        if 2 <= len(w) <= 6:
            short_word_counts[w] += weight
        padded = f"^{w}$"
        for i in range(len(padded) - 2):
            tri = padded[i : i + 3]
            trigram_counts[tri] += weight

    # Quantize top trigrams to 1..=255 via log scaling
    top_tris = trigram_counts.most_common(max_trigrams)
    max_log = math.log(top_tris[0][1] + 1.0) if top_tris else 1.0

    # Deduplicate on 24-bit FNV-1a hash (keep max score on collision)
    tri_map: dict[int, int] = {}
    for tri, cnt in top_tris:
        h24 = fnv1a_24(tri.encode("utf-8"))
        score = max(1, min(255, int(round((math.log(cnt + 1.0) / max_log) * 254.0)) + 1))
        if h24 not in tri_map or score > tri_map[h24]:
            tri_map[h24] = score

    sorted_tris = sorted(tri_map.items(), key=lambda kv: kv[0])

    # Top short words hashed with 32-bit FNV-1a, sorted ascending
    top_shorts = [w for w, _ in short_word_counts.most_common(max_short_words)]
    sorted_short_hashes = sorted({fnv1a_32(w.encode("utf-8")) for w in top_shorts})

    lang_bytes = lang.encode("ascii")[:4].ljust(4, b"\x00")
    flags = 1 if is_rtl else 0

    header = struct.pack(
        "<4sBBBB4sHH",
        b"LYO1",
        1,
        script_kind,
        flags,
        0,
        lang_bytes,
        len(sorted_tris),
        len(sorted_short_hashes),
    )

    body = bytearray()
    for h24, score in sorted_tris:
        packed = (h24 << 8) | (score & 0xFF)
        body.extend(struct.pack("<I", packed))
    for h32 in sorted_short_hashes:
        body.extend(struct.pack("<I", h32))

    return header + bytes(body)


def main() -> None:
    parser = argparse.ArgumentParser(description="Compile Layo LYO1 binary language packs.")
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "assets" / "lang",
    )
    parser.add_argument(
        "--corpus-dir",
        type=Path,
        default=None,
        help="Optional directory with external <lang>.txt frequency lists or corpora.",
    )
    args = parser.parse_args()
    args.out_dir.mkdir(parents=True, exist_ok=True)

    total_bytes = 0
    for lang, (script_kind, is_rtl, seed_text) in sorted(SEED_CORPORA.items()):
        weights: list[tuple[str, int]] = [(w, 10) for w in extract_words(seed_text)]
        if args.corpus_dir:
            ext = args.corpus_dir / f"{lang}.txt"
            if ext.exists():
                weights.extend(load_external_corpus(ext))

        blob = build_pack(lang, script_kind, is_rtl, weights)
        out_file = args.out_dir / f"{lang}.lang"
        out_file.write_bytes(blob)
        total_bytes += len(blob)
        print(f"  {lang:4s} -> {out_file.name:8s} ({len(blob):6d} bytes)")

    print(f"\nBuilt {len(SEED_CORPORA)} language packs ({total_bytes / 1024:.1f} KB total).")


if __name__ == "__main__":
    main()
