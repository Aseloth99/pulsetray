<h1 align="center">PulseTray</h1>

<p align="center"><strong>Windows bildirim alanında bekleyen hafif bir sistem izleyici: simgeye tıklayın, bilgisayarınızı görün.</strong></p>

<p align="center"><a href="README.md">English</a> | <b>Türkçe</b></p>

<p align="center">
  <img alt="Lisans: MIT" src="https://img.shields.io/badge/lisans-MIT-blue">
  <img alt="Platform: Windows 10 ve 11" src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4">
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB">
  <img alt="Arka uç: Rust" src="https://img.shields.io/badge/arka%20u%C3%A7-Rust-DEA584">
  <img alt="Svelte 5" src="https://img.shields.io/badge/Svelte-5-FF3E00">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/pulsetray-dark.webp">
    <img alt="PulseTray paneli, Gelişmiş modda, örnek verilerle" src="docs/images/pulsetray-light.webp" width="720">
  </picture>
  <br>
  <sub>Panelin Gelişmiş modu, örnek verilerle ve Türkçe arayüzle (uygulama İngilizce de konuşur).</sub>
</p>

PulseTray tepside durur ve siz açana kadar neredeyse hiçbir şeye mal olmaz. Simgeye tıklayınca (ya da **Ctrl+Alt+P** ile) küçük bir panel açılır: işlemci, bellek, ekran kartı, ağ, disk, pil, gecikme, Wi-Fi, en çok kaynak kullanan uygulamalar ve sistem bilgileri. Bir Tauri 2 uygulamasıdır: ölçümü Rust arka ucu yapar, görünümü Svelte 5 arayüzü çizer.

## Öne çıkanlar

- **On kutucuk** (İşlemci, Bellek, Ekran kartı, Ağ, Disk, Pil, Gecikme, Wi-Fi, Uygulamalar, Sistem; NPU'su olan bilgisayarda bir de NPU), Klasik görünümde ve daha ayrıntılı Gelişmiş görünümde. Bilgisayarınızda anlamı olmayan kutucuklar (masaüstünde pil, bağdaştırıcısı olmayan makinede Wi-Fi, sayacı olmayan ekran kartı) hiç görünmez; Ayarlar nedenini yazar.
- **Sensörler için varsayılan olarak yönetici hakkı gerekmez.** Her şey Windows'un zaten sunduğu arayüzlerden gelir (performans sayaçları, grafik çekirdeğinin performans arayüzü, sürücüsü getiriyorsa NVIDIA'nın NVML'i, WLAN API'si, pil ve depolama IOCTL'leri). İstisnalar ve Windows'un vermediği değerler için isteğe bağlı Sensör Desteği [Sensörler](#sensörler-neler-var-neler-yok) bölümünde.
- **Panel kapalıyken de kaydedilen grafikler**, 1 saate kadar; ayrıca "Bu tepe kimdi?" (işlemci, bellek, disk ya da ekran kartı grafiğinin üzerine gelin).
- **Mini Gösterge:** masaüstünde her zaman üstte duran küçük bir kart (FPS ve %1 düşük değeri, CPU, GPU, RAM, ağ, disk). Odak çalmaz, tam ekran uygulamalarda gizlenir.
- **Tüm Uygulamalar** (Ctrl+F): çalışan her uygulama tek listede; arama, sıralama ve ayrıntılar: ne olduğu, sürümü, klasörü, başlangıcı, grafikleri ve her işlemin komut satırı.
- **Bağlantılar:** hangi uygulama hangi siteye ya da adrese bağlı, bilgisayarınızda hangi portlar açık ve ağdaki başkaları oraya ulaşabilir mi.
- **Bu dosyayı kim kullanıyor?** (Tüm Uygulamalar > Dosyalar): silinemeyen, taşınamayan ya da adı değiştirilemeyen dosyayı yapıştırın, seçin ya da pencereye bırakın; PulseTray onu açık tutan programları söyler, klasörlerde de çalışır. Yönetici hakkı gerekmez.
- **Geçmiş** (Ctrl+H): işlemci, bellek, ekran kartı, sıcaklık, ağ, disk, güç ve pilin son 6 saati, 24 saati, 7 ve 30 günü. Bir ana tıklayınca o sırada işlemciyi, belleği, ekran kartını ve diski hangi uygulamaların kullandığı açılır. Yeniden başlatınca silinmez, bilgisayarınızda kalır.
- **Veri kullanımı:** son 31 günün gün gün indirme ve yüklemesi, bu ay ve son 30 gün; son 1 saatte, bugün ya da son 30 günde ağı hangi uygulamaların kullandığı, Windows'un kendi kayıtlarından (yönetici hakkı gerekmez).
- **İsteğe bağlı uyarılar**, Windows bildirimi olarak (disk dolmak üzere, bellek sınıra yaklaştı, yüksek sıcaklık, disk sağlığı kötüleşti, bir uygulama işlemciyi yiyor).
- **Tepsi ekstraları:** tepsi simgesi olarak canlı işlemci, ekran kartı ya da RAM yüzdesi veya işlemci ya da ekran kartı sıcaklığı, canlı değerlerle ipucu ve temaya uyan sağ tık menüsü.
- **CSV günlüğü** (isteğe bağlı): değerler 2, 5 ya da 30 saniyede bir, her gün bir CSV dosyasına yazılır; tabloda açmak ya da geriye bakmak için.
- **Hızlı geçiş:** Gelişmiş görünümde kutucuğun başlık rozetine ya da grafiğin adına (yanındaki küçük okla) tıklayarak değeri veya grafiği oradan değiştirme; örneğin işlemcide kullanım yerine sıcaklık ya da hız. Grafiklerin altındaki "Grafik ekle" ile bir grafik daha eklenir (işlemci, bellek, ekran kartı ve disk hepsini aynı anda gösterebilir), grafiğin yanındaki × (ya da menüsü) ile kaldırılır. Aşağıdaki seçimle aynıdır. Her grafiğin başlığında kapsadığı sürenin ortalaması ve tepe değeri yazar.
- **Kutucuk başına özelleştirme:** Gelişmiş görünümde her kutucuk için gizleme, sıralama, satırları, başlık rozetini ve grafikleri seçme.
- **İki görsel tasarım** (Neumorfik ve Cam), açık, koyu ya da sistem teması; Türkçe ve İngilizce.
- **Kendini günceller:** 4 saatte bir denetim, ilerlemeli indirme, SHA-256 doğrulaması, sessiz yeniden başlatma; yeni sürüm açılışta sürekli düşerse otomatik geri dönüş.

<p align="center">
  <img alt="PulseTray paneli, Cam tasarımı ve koyu temayla, Gelişmiş modda, örnek verilerle" src="docs/images/pulsetray-dark-cam.webp" width="720">
  <br>
  <sub>Cam tasarımı, koyu temayla (Ayarlar > Görünüm > Tasarım).</sub>
</p>

## Neler gösterir

| Kutucuk | Klasik görünüm | Gelişmiş modda ek olarak |
|---|---|---|
| İşlemci | yük, hız | model, çekirdek ve iş parçacığı sayısı, taban hız, önbellek, sıcaklık, çekirdek başına çubuklar (üzerine gelince yük ve hız), ölçülüyorsa onu neyin sınırladığı (güç, akım, sıcaklık) |
| Bellek | RAM ve sanal bellek (sayfa dosyası) halkaları | kullanılabilir, önbellek, ayrılan bellek, bellek türü, hızı, modülleri, üreticisi |
| Ekran kartı | yük, bellek | çekirdek ve bellek hızı, sıcaklık, fan, güç (NVIDIA), NVIDIA, AMD ya da Intel sürücüsünün bildirdiği sınır nedeni, her ekran kartı için ayrı sekme |
| NPU | yük, paylaşılan bellek | model, NPU'yu kullanan uygulamalar, yük ve bellek grafikleri; yalnızca NPU'su olan bilgisayarlarda görünür |
| Ağ | hız, bugünkü toplam | bağdaştırıcı, IP, bağlantı hızı, bugün / oturum / açılıştan beri tablosu; başlıktaki saat simgesi veri kullanımı sayfasını açar |
| Disk | doluluk (%90 üstü kırmızı), okuma ve yazma hızı | etkinlik süresi, tüm sürücüler, her fiziksel diskin etkinliği, okuması ve yazması (sekmeler; çok diskte liste), fiziksel disk modelleri, disk sağlığı |
| Pil | şarj, güç, dolma ya da bitme süresi | sağlık, kalan enerji (Wh), voltaj, döngü sayısı, güç ve şarj grafikleri; başlıktaki saat simgesi pil geçmişini açar |
| Gecikme | 3 dakikalık ya da süresiz test | hedef başına ortalama, en az, en çok, sapma, kayıp, grafikler, sürekli ölçüm |
| Wi-Fi | sinyal, hız (bağlı değilken: durum ve çevredeki ağlar) | ağ adı, standart (Wi-Fi 5, 6, 7); bağlı değilken bağdaştırıcı, ağ sayısı, en güçlü ağ |
| Uygulamalar | işlemci, RAM, disk ya da ekran kartına göre en çok kullanan uygulamalar, simgeleriyle | işlem sayısı, sütunda yer varsa 10 uygulamaya kadar; sağ tık: dosya konumunu aç, görevi sonlandır (bir kez daha sorar) |
| Sistem | açık kalma süresi, işletim sistemi | anakart, yapı numarası, iş parçacığı ve tutamaç sayısı |

### Bilmeniz gerekenler

- **Pil geçmişi**, Windows'un kendi pil raporundan gelir (`powercfg /batteryreport /xml`, yönetici gerekmez): sağlığın ilk kayıttan bugüne seyri, son 14 güne kadar her günün ekran açık süresi (pilde ve prizde; Windows eski günleri haftalık tuttuğu için bazen daha az gün olur, başlık kaç gün olduğunu yazar) ve son günlerin şarj seviyesi.
- **Özelleştir** (Ayarlar > Modüller, kaydırıcı simgesi): Gelişmiş görünümde her kutucuğun satırlarını, başlık rozetini ve grafiklerini (istediğiniz kadar, istediğiniz sırada) seçersiniz; soldaki canlı önizlemede de grafik ekleyip değiştirebilir ve kaldırabilirsiniz. Uygulamalar'da ayrıca açılış sekmesi, liste uzunluğu, sekmeler, simgeler ve ×n sayacı; Gecikme'de grafik, özet değerler ve IP satırı vardır. Bilgisayarınızın ölçemediği seçenekler soluktur ve seçilemez, altında nedeni yazar; daha önce seçilmişse kutucuk ilk ölçülebilen seçeneğe döner.
- **Paneli iğneleyin:** açık kalır, sürüklenir, yeniden boyutlanır; boyutunu Klasik ve Gelişmiş için ayrı hatırlar.
- **Wi-Fi ve konum (Windows 11 24H2 ve sonrası):** Windows ağ adını, sinyali ve çevredeki ağları yalnızca masaüstü uygulamalarının konuma erişimi açıkken verir; izin yokken bunları istemek Windows'un konum sorusunu açar. PulseTray bu izni hiç istemez: izin kapalıysa Wi-Fi kutucuğu bağdaştırıcıyı, durumu (bağlı, bağlı değil, kapalı) ve bağlantı hızını gösterir; altında tek satırlık bir not ve Windows'un konum sayfasını açan **Konum Ayarları** düğmesi olur. Ayar yalnızca okunur, değiştirilmez.
- **Kutucukları** gizleyebilir ve sıralayabilirsiniz; Klasik ve Gelişmiş görünüm için ayrı ayrı. İlk açılışta Gecikme ve Wi-Fi kapalı, Sistem açık gelir. PulseTray ilk çalışmada açılışta başlayacak şekilde kurulur; Ayarlar > Genel > **Açılışta Başlat** bunu kapatır ve sonradan kendiliğinden açılmaz.
- **Grafikler:** Gelişmiş modda 3 dakika, 15 dakika ya da 1 saat geriye gider; panel kapalıyken de kaydedilir. Grafiğin ne gösterdiği ölçeğin yanında yazar; üzerine gelince o anki değer çıkar.
- **Bu tepe kimdi?** İşlemci, bellek, disk ve ekran kartı grafiklerinin üzerine gelince o anda en çok kullanan 3 uygulama görünür. Uygulama listesi panel kapalıyken de 6 saniyede bir ölçülüp son 1 saat saklanır. Ekran kartı için yalnızca ekran kartı sayaçlarının çalıştığı anlar bilinir (ekran kartı kutucuğu, tepsi simgesi ya da mini göstergede GPU).
- **Uyarılar** (Ayarlar > Uyarılar, hepsi siz açana kadar kapalı): disk dolmak üzere (%85 / 90 / 95), ayrılan bellek sınırının %90'ını 30 sn geçti, ekran kartı 30 sn boyunca 80 / 85 / 90 °C'yi geçti (diskler kendi uyarı sıcaklığında), disk sağlığı kötüleşti (aynı durum bir kez; yeniden başlatınca tekrar etmez), bir uygulama 5 dakika işlemcinin %30 / 50 / 80'ini kullandı. Oyun ya da tam ekran video sırasında bekletilir; bildirime tıklamak paneli açar. Açık bir uyarı, gerektirdiği değerleri panel kapalıyken de okur.
- **Disk sağlığı:** NVMe disklerde yönetici hakkı gerekmeden sağlık durumu (İyi / Dikkat / Kötü), sıcaklık, ömür kullanımı, yazılan veri ve çalışma saati; SATA disklerde destekleniyorsa sıcaklık. Disk kutucuğunun başlığında en sıcak disk de gösterilebilir.
- **Veri kullanımı sayfası** (Ağ kutucuğundaki saat simgesi): bugün, bu ay ve son 30 gün; son 31 günün her günü için bir çubuk; son 1 saatte, bugün ya da son 30 günde ağı kullanan uygulamalar. Günler PulseTray'in kendi sayacıdır (Ağ kutucuğundaki "Bugün"); PulseTray'in saymadığı önceki günler ve yalnızca bir kısmını saydığı bir gün (kurulduğu gün, geç açıldığı bir gün; Windows belirgin biçimde daha fazlasını gördüyse) Windows'un veri kullanımı kayıtlarından gelir (Ayarlar > Ağ ve İnternet > Veri kullanımı), Windows bunları PulseTray çalışsa da çalışmasa da her ağ için tutar. Uygulama listesi Windows'un kendi kaydıdır, en çok bir dakika geriden gelir; Windows'un bir uygulamaya bağlayamadığı trafik (çoğunlukla WSL gibi bir sanal makine) ayrıca gösterilir. Yalnızca sayfa açıkken okunur.
- **İşlemciyi ve ekran kartını neyin sınırladığı:** işlemcinin sınırlayıcıları (güç, akım, sıcaklık) bir kaynak ölçtüğünde (Windows, açık bir HWiNFO ya da Ryzen 9000'de Sensör Desteği'nin yardımcısı); ekran kartının nedenleri NVIDIA (NVML), AMD (ADL) ya da Intel (Level Zero) sürücüsünden. Ölçen bir kaynak yoksa satır görünmez: hiçbir zaman tahmin edilmez.
- **Tüm Uygulamalar** (Ctrl+F ya da Uygulamalar kutucuğunun altındaki bağlantı): imleç listenin üstündeyken satırlar yer değiştirmez; arama klasörü ve işlem numarasını da bulur. Liste yalnızca sayfa açıkken ölçülür.
- **Bağlantılar** (Tüm Uygulamalar'ın ikinci sekmesi) Windows'un bağlantı tablosunu okur, trafiğin kendisine bakmaz. Site adları Windows'un kendi DNS önbelleğinden gelir, ağa bir şey sorulmaz; kendi sorgusunu yapan uygulamalarda (güvenli DNS kullanan tarayıcılar) yalnızca adres görünür. Bilgisayarın içindeki bağlantılar istenene kadar gizlidir.
- **Dosyalar** (Tüm Uygulamalar'ın üçüncü sekmesi) bir dosyayı ya da klasörü hangi programların açık tuttuğunu yalnızca siz sorunca Windows'un kendisine sorar. Klasörde içindeki her şeye bakar (en çok 60.000 dosya ve klasör, en fazla 9 saniye kadar); hepsine bakamadıysa bunu yazar. Bağlantıların peşinden gitmez, yalnızca bulutta duran dosyalara dokunmaz, hiçbir şeyi değiştirmez. "Penceresine Git" programı öne getirir; sonlandırmak bir kez daha sorar.
- **Geçmiş** (Ctrl+H ya da başlıktaki saat simgesi): uygulamanın veri klasörüne dakikada bir satır, bir satır da o dakikanın ilk beş uygulaması için: bilgisayar hiç kapanmazsa 30 gün için yaklaşık 30 MB. Grafikte bir ana tıklamak (ya da ok tuşları ve Enter) o anın uygulamalarını listeler; uzun aralıklarda ortalamalarını, ipucunda da en yoğun dakikalarını gösterir. 1.3 sürümünden önceki günlerde yalnızca ilk uygulama bilinir. Bilgisayarın kapalı ya da uykuda olduğu zamanlar taralı görünür, sıfır gibi çizilmez. Ayarlar > Genel > **Geçmişi Tut** kapatır ya da siler.
- **CSV günlüğü** (Ayarlar > Genel, varsayılan kapalı): 2, 5 ya da 30 saniyede bir satır, `Belgeler\PulseTray Logs\PulseTray YYYY-AA-GG.csv` dosyasına (UTF-8, virgülle ayrılmış, başlıklar uygulamanın dilinde): işlemci yükü, hızı, sıcaklığı, gücü ve onu neyin sınırladığı, RAM, ayrılan bellek, her ekran kartının yükü, sıcaklığı, gücü, hızı, belleği ve sınırı, disk ve ağ hızları, pil, FPS ve %1 düşük değeri. Ölçülmeyen değer boş hücredir. Günün dosyası Excel'de açıkken satırlar bir sonrakine yazılır (`PulseTray YYYY-AA-GG (2).csv`). 30 günden eski günlükler silinir (yalnızca PulseTray'in kendi yazdıkları, bugünden sonraki bir tarihi taşıyan asla).
- **Tepsi simgesi** (Ayarlar > Görünüm): logo, canlı işlemci, ekran kartı veya RAM yüzdesi ya da işlemci veya ekran kartı sıcaklığı (°C; sıcaklık uyarısının eşiğine 10 °C kala kare turuncuya, eşikte kırmızıya döner). Ölçülen sıcaklık yoksa logo kalır. **Tepsi menüsü** (sağ tık): güncelleme varsa en üstte **Güncelle · vX**; **Göster** (panel iğneli ve açıksa **Gizle**), **Ayarlar**, **Tema** (Sistem, Koyu, Açık; panelin, mini göstergenin ve menünün temasını anında değiştirir), **Mini Gösterge** (açıksa işaretli), **Çıkış**. Simgeye tek tıklamak paneli açar ya da kapatır.
- **Tasarım** (Ayarlar > Görünüm): *Neumorfik* (varsayılan, yumuşak kabartmalı yüzeyler) ya da *Cam*: hafif bir gradyan üstünde buzlu cam paneller. Pencere şeffaf olduğundan bulanıklık yalnızca sayfanın kendi çizdiği arka planı bulanıklaştırır, masaüstünü değil; bu yüzden panelin cam arka planı sayfanın içinde statik bir gradyandır, mini gösterge ve tepsi menüsü ise opak, cam görünümlü bir dolgu kullanır. Tanınmayan kayıtlı değerler Neumorfik açılır.
- **Dil:** Otomatik (sistem dilini izler), TR · Türkçe ya da US · English.

### Neden Yavaş?

Tepsi menüsünde ve panelin üstünde. 5 saniye ölçer ve bilgisayarı en çok neyin yavaşlattığını söyler: dolan bellek, tam yükteki ya da ısıdan yavaşlayan işlemci, geciken disk, dolmak üzere olan sürücü, meşgul ekran kartı ve benzerleri. Her nedenin arkasındaki uygulamaları gösterir; istenirse oradan sonlandırılır. Bir uyarı da (Ayarlar > Uyarılar) penceresi olmayan bir uygulama işlemciyi 10 dakika boyunca meşgul edince haber verir.

### Mini Gösterge ve FPS

Masaüstünde her zaman üstte duran küçük bir kart. İstediğiniz yere sürüklenir (yeri hatırlanır); odak çalmaz ve Alt+Tab'da görünmez; istenirse tıklamaları geçirir (Ayarlar > Mini Gösterge > **Tıklamaları Geçir (Kilitli)**) ve tam ekran oyun ya da videoda gizlenir (kapatılabilir). Opaklık %50–100 arasında, 10'ar 10'ar seçilir (varsayılan %90): düşük değerlerde arkada kayan içerik (sohbet, video) kartın içinden görünür, titreme gibi durabilir ve yazılar zor okunur. FPS en üstte iri yazılır: 60 ve üstü yeşil, 30–59 turuncu, 30 altı kırmızı. Yanında **%1 düşük** değeri: son 20 saniyedeki karelerin en yavaş %1'inin ortalama kare hızı (aynı renklerle); ortalamanın gizlediği takılmaları gösterir. Disk satırında Windows sürücüsünün boş alanı da yazar. Sayılar değişirken oklar, birimler ve satırlar yerinde kalır. Panelde tema ya da dil değişince gösterge de anında değişir. Ayarlar > Mini Gösterge'den ya da tepsi menüsünden açılır.

**FPS** (gösterge ayarlarından seçilir), öndeki uygulamanın karelerini sayar. Oyuna hiçbir şey eklenmez: PulseTray, Windows'un her sunulan karede yazdığı ETW olaylarını dinler (PresentMon ve Xbox Game Bar'ın da kullandığı olaylar); DirectX 10/11/12 için DXGI, DirectX 9 için D3D9. Vulkan ve OpenGL için grafik çekirdeğinin sunum geçmişi yalnızca öndeki uygulama DirectX kullanmıyorsa birkaç saniyeliğine dinlenir, çünkü o kaynak oyun çalışırken saniyede on binlerce olay üretir. Ölçüm yalnızca göstergede FPS seçiliyken çalışır. Yönetici ya da "Performance Log Users" grubunda bir hesap gerekir. Tarayıcılar kareleri ayrı bir işlemde çizdiği için onlarda görünmez.

### Gecikme testi

Arka planda kendiliğinden ping atılmaz. Test yalnızca siz başlatınca (3 dakika ya da süresiz) ya da Gelişmiş modda **Sürekli ölçüm** açıkken ve panel açıkken çalışır (o zaman zamanlı test yoktur, kart "Sürekli ölçülüyor" der). Oyun, video gibi tam ekran bir uygulama öndeyse ölçüm kendiliğinden durur. Hedefler (varsayılan: ağ geçidi, Cloudflare 1.1.1.1, Google 8.8.8.8; en fazla 6) Ayarlar'dan değişir; Gecikme modülü kapalıyken bu bölüm görünmez. Windows'un `IcmpSendEcho` işlevini kullanır, yönetici gerekmez.

## Sensörler: neler var, neler yok

Hepsi yönetici hakkı olmadan, yalnızca Windows'un kendi sunduklarıyla çalışır; tek istisna FPS'tir (yukarıya bakın). Windows'un bir bilgisayarda vermediği değerler isteğe bağlı Sensör Desteğinden (aşağıda) gelebilir.

- **CPU yükü:** Çekirdeklerin meşgul olduğu sürenin payı (toplam, çekirdek başına ve uygulamalar için aynı ölçü). Görev Yöneticisi bunu bir de anlık hız / taban hız oranıyla çarpar: turboda bazı çekirdekler boştayken bile %100 gösterebilir, PulseTray göstermez.
- **CPU sıcaklığı:** En sıcak ACPI ısı bölgesi; çoğu makinede işlemcidir ama anakart belirler, yaklaşık değer sayın. AMD Ryzen masaüstlerinin çoğunda Windows bunu hiç vermez. MSI Afterburner ya da HWiNFO çalışırken PulseTray gerçek çip sıcaklığını bu araçların yayımladığı paylaşımlı bellekten okur (PulseTray tarafında sürücü ve yönetici hakkı gerekmez; HWiNFO'da *Shared Memory Support* açılmalı), ipucu kaynağı yazar. Bunlar yoksa açıldığında Sensör Desteği sağlar.
- **CPU gücü:** Windows'un "Energy Meter"ından gelir, o da yalnızca Intel'de vardır. AMD Ryzen'de çekirdek sürücüsü olmadan watt yoktur, PulseTray bunu kendiliğinden kurmaz; çalışan bir Afterburner ya da HWiNFO sıcaklıkla aynı yoldan watt'ı sağlar, ya da isteğe bağlı Sensör Desteği.
- **GPU hızı ve sıcaklığı:** Windows'un performans arayüzünden (Görev Yöneticisi'ndeki gibi).
- **GPU gücü ve fan:** NVIDIA'da sürücüden gelir; diğer kartlarda Sensör Desteği tamamlayabilir. Uyuyan ekran kartı sırf okumak için uyandırılmaz.
- **Uygulama başına canlı ağ kullanımı** (saniye saniye) yönetici hakkı ister; bu yüzden Uygulamalar kutucuğunda yoktur. Veri kullanımı sayfası bunun yerine uygulama başına kullanımı Windows'un kendi kayıtlarından gösterir (en çok bir dakika geriden).
- Uygulamalar kutucuğu hızlı bir sıralamadır, muhasebe aracı değil; değerler Görev Yöneticisi'nden farklı çıkabilir. WSL 2 ya da başka bir sanal makinenin içinde yapılan iş (örneğin ekran kartında çalışan bir CUDA işi) programlara tek tek bölünemez: işlemci, bellek ve ekran kartı yükü `vmmem` satırında toplanır. "Görevi sonlandır", PulseTray'in kendi işlemlerine ve Windows'un kritik işlemlerine dokunmaz.

### İsteğe bağlı Sensör Desteği

Kapalı başlar; PulseTray onsuz da eksiksiz çalışır. Bir kutucuk bu bilgisayarda okuyamadığı bir değere sahipse (örneğin AMD Ryzen'de işlemci sıcaklığı ve gücü, NVIDIA dışı kartlarda ekran kartının gücü ve fanı, bir diskin sıcaklığı) küçük bir **Sensör Desteğini Kur** önerisi gösterir; bu öneri kalıcı olarak kapatılabilir. Anahtar Ayarlar > Genel'de de vardır. Onaydan sonra:

- LibreHardwareMonitor 0.9.6'yı (MPL-2.0) resmî GitHub sürümünden indirir; sürüm sabittir ve SHA-256 ile doğrulanır;
- bir kez yönetici izni isteyerek `Program Files\PulseTray Sensors` klasörüne kurar (yalnızca SYSTEM ve yöneticiler okuyabilir); LibreHardwareMonitor'ın ihtiyaç duyduğu PawnIO sürücüsü (2.0 veya yenisi) yoksa onun kendi kurulum penceresi bir kez açılır;
- PulseTray'le birlikte başlatır, PulseTray kapanınca durdurur; bunu SYSTEM olarak çalışan bir zamanlanmış görevle yapar: penceresi ve tepsi simgesi olmaz, bir daha izin istemez, arkada çalışır kalmaz; Windows'un uyuttuğu ikinci bir ekran kartı uyandırılmaz;
- sensör sayfasını (varsayılan port 8085) yalnızca PulseTray'in bildiği rastgele bir parolayla korur; parola Windows kullanıcısı için şifreli saklanır. Güvenlik duvarı değiştirilmez.

Windows'un kendi değerleri her zaman önce gelir; LibreHardwareMonitor yalnızca boşlukları doldurur ve değerler ait oldukları kutucukta görünür. Sensör Desteği kapatılınca kurduğu her şeyi (görev, klasör, PawnIO'yu o kurduysa PawnIO) kaldırmayı önerir. Kendi kurduğunuz bir LibreHardwareMonitor'a dokunulmaz; web sunucusu açıksa yalnızca okunur.

## Kurulum

### Resmî sürüm

Kurulum dosyası ve taşınabilir çalıştırılabilir dosya: **https://macik.com.tr**

Her [GitHub sürümünde](https://github.com/Aseloth99/pulsetray/releases/latest) o sürümün etiketindeki kaynaktan derlenmiş bir exe de bulunur. Güncellemelerini resmî sürümle aynı kanaldan alır.

**Katılımsız kurulum:** aynı exe `PulseTray-Katılımsız.exe` adıyla kaydedilip (adında "Katılımsız" ya da "Katilimsiz" geçmesi yeter) açılınca programı bu kullanıcıya kurar; soru sormaz, yönetici izni istemez: `%LOCALAPPDATA%\Programs\PulseTray` klasörüne kopyalanır, Başlat menüsü ve masaüstü kısayolu ile Ayarlar > Uygulamalar'da bir kaydı olur, oradan kaldırılabilir (ya da `PulseTray.exe --kaldir`; sessiz kaldırma için `--sessiz` eklenir). Başka bir adla exe taşınabilir olarak çalışır.

Windows 10 ya da 11 ve WebView2 çalışma zamanı gerekir. Kurulum dosyası PulseTray'i kullanıcı başına kurar (yönetici hakkı gerekmez); WebView2 yoksa onu da indirir.

### Kaynaktan

Gerekenler:

- Windows 10 ya da 11, [Windows için Tauri önkoşulları](https://v2.tauri.app/start/prerequisites/#windows) (Microsoft C++ Build Tools, WebView2)
- [Rust](https://rustup.rs) (araç zinciri `rust-toolchain.toml` içinde sabittir; rustup onu kendisi kurar)
- Node.js 22.18 ya da yenisi (testler Node'un yerleşik TypeScript tür temizlemesine dayanır, 22.18'den itibaren varsayılan olarak açıktır)

```powershell
git clone https://github.com/Aseloth99/pulsetray.git
cd pulsetray
npm install
npm run tauri dev
```

`npm run tauri dev`, Vite geliştirme sunucusunu ve uygulamayı başlatır.

> **Kendi derlediğiniz sürümler için bilmeniz gerekenler.**
> - Ayarlar yeni olduğu ilk çalışmada PulseTray kendini **Açılışta Başlat** için kaydeder: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` altında, çalışan exe'yi gösteren `PulseTray` adlı bir değer. Bu `npm run tauri dev` için de geçerlidir (web görünümünün ayar deposu geliştirme ve yayın sürümlerinde ayrı olduğundan geliştirme çalışması da ilk çalışma sayılır) ve kurulu resmî kopyanın girdisini devralır. Denemeler için `src-tauri/tauri.conf.json` içinde başka bir `identifier` verin: girdi o zaman `PulseTray (<identifier>)` adını alır, ayar deposu da ayrı olur. Ayarlar > Genel > Açılışta Başlat bunu kapatır.
> - Derlediğiniz bir yayın sürümü resmî sürümle aynı güncelleme kanalını kullanır ve **Güncellemeleri Otomatik Kur** varsayılan olarak açıktır: sunucu sizinkinden yeni bir sürüm sunduğunda kendi exe'nizin yerine geçer. İstemiyorsanız Ayarlar > Genel'de iki güncelleme seçeneğini de kapatın. Geliştirme sürümü güncelleme denetlemez ve kendini değiştirmez.

## Kullanım

| Ne yaparsınız | Ne olur |
|---|---|
| Tepsi simgesine tıklayın ya da **Ctrl+Alt+P** | paneli açar veya kapatır (kısayol Ayarlar > Genel'den kapatılabilir; birleşimi başka bir uygulama kullanıyorsa Ayarlar söyler) |
| Tepsi simgesine sağ tıklayın | tepsi menüsü |
| **Esc** | Ayarlar / pil geçmişi / güncelleme ekranından geri döner, sonra paneli kapatır (iğneli değilse) |
| Başlık: **Gelişmiş** anahtarı | Klasik ya da Gelişmiş görünüm |
| Başlık: sığdırma simgesi (**İçeriğe Göre Sığdır**) ya da bir kenara çift tıklama | paneli kutucukların istediği boyuta getirir (panel o boyutta değilken görünür) |
| Başlık: iğne simgesi (**Üstte Tut**) | paneli açık tutar; sürüklenir ve yeniden boyutlanır |
| Başlık (Gelişmiş görünüm): güneş / ay simgesi | hızlı açık / koyu geçişi (Sistem seçimi Ayarlar'da kalır) |
| Başlık: dişli simgesi | Ayarlar |
| Başlık: saat simgesi ya da **Ctrl+H** | Geçmiş |
| **Ctrl+F** ya da Uygulamalar'ın altındaki bağlantı | aramalı Tüm Uygulamalar; ikinci sekmesi Bağlantılar |
| Grafiğin üzerine gelin | o anki değer ve tepede en çok kullanan uygulamalar |
| Uygulamalar'da bir uygulamaya sağ tıklayın | dosya konumunu aç, görevi sonlandır |

Ayarlar bölümleri: **Görünüm** (tema, tasarım, dil, tepsi simgesi), **Modüller** (kutucukları göster, gizle, sırala, Özelleştir; modül açıkken Gecikme Hedefleri), **Mini Gösterge**, **Uyarılar**, **Genel** (kısayol, Açılışta Başlat, güncelleme seçenekleri, sürüm, **Kontrol Et**, macik.com.tr bağlantısı, Çıkış).

## Güncelleme ve duyurular

4 saatte bir PulseTray, `https://macik.com.tr/api/updates/check` adresine (uygulama adı ve kurulu sürümle) yeni bir sürüm olup olmadığını sorar. Denetim yalnızca sorar; hiçbir şey indirmez. Ayarlar > Hakkında > **Güncellemeleri Otomatik Kontrol Et** ile kapatılabilir; elle **Kontrol Et** her zaman çalışır.

- Yeni sürüm varsa panelde ve tepsi menüsünde **Güncelle · vX** çıkar. Tıklayınca güncelleme ekranı açılır (sürüm, indirme boyutu, sürüm notları düz metin olarak). **Güncelle**'ye basınca paket indirilir (ilerleme çubuğu ve **İptal** ile), doğrulanır, uygulama sessizce yeni sürümle yeniden başlar ve "güncellendi" bildirimi gelir. Hata olursa aynı ekranda gösterilir ve **Tekrar Dene** çıkar; eski sürüm çalışmaya devam eder.
- **Güncellemeleri Otomatik Kur** (otomatik kontrol açıkken kullanılabilir, varsayılan açık) indirme ve kurulumu arka planda yapar; panel kapalıyken ve gecikme testi çalışmıyorken kurulur. Sunucu SHA-256 sağlama toplamı vermediyse otomatik kurulum yapılmaz, güncelleme yalnızca sunulur.
- İndirme, https üzerinden `macik.com.tr` adresinden gelmeli ve sunucunun SHA-256 değeriyle eşleşmelidir (yönlendirmeler adım adım denetlenir); kullanılmadan önce eksiksiz bir `.exe` olduğu denetlenir.
- Yeni sürüm açılışta iki kez ölürse önceki sürüm otomatik geri gelir ve o sürüm bir daha sunulmaz.
- Sunucu tek satırlık bir **duyuru** gönderebilir. Panelin üstünde çıkar ve ✕ ile kapatılır. Duyurudaki bağlantı yalnızca macik.com.tr üzerindeki bir https adresiyse açılır.

## Komut satırı (betikler ve yapay zekâ için)

`PulseTray.exe --cli <komut> [seçenekler]` PulseTray'in ölçtüğü değerleri pencere açmadan JSON olarak verir; tepsi simgesi, bildirim ve güncelleme denetimi yoktur. PulseTray açıkken de çalışır ve açık uygulamayla hiç konuşmaz. Kaynaktan: `src-tauri` içinde `cargo run -- --cli <komut>`.

stdout'taki her satır tek bir JSON nesnesidir: ilerleme satırları `{"event":"progress",...}` ve en sonda tek bir sonuç, `{"ok":true,...}` ya da `{"ok":false,"error":{"code":"...","message":"..."}}`. Anahtarlar İngilizcedir. Çıkış kodları: `0` başarılı, `1` iş başarısız ya da durduruldu, `2` yanlış komut, seçenek ya da değer. `--result DOSYA` sonucu ayrıca bir JSON dosyasına yazar.

| Komut | Ne yapar |
| --- | --- |
| `snapshot` | Hepsi bir arada: işlemci (mantıksal işlemci başına yük, saat hızı, sıcaklık, güç), ekran kartları ve NPU'lar (yük, bellek, sıcaklık, saat hızları, fan, güç), bellek ve ayrılmış bellek, diskler (etkinlik, birimler ve sürücü başına model, sıcaklık ve NVMe sağlığı), ağ (hız, bağdaştırıcı, Wi-Fi), pil, sistem sayıları ve en çok kaynak kullanan uygulamalar. `--interval SANİYE` yüklerin ve hızların ölçüldüğü süredir (varsayılan 0,5), `--top N` her listenin uzunluğu (varsayılan 5) |
| `watch` | Aynı alanlar tekrar tekrar, her örnek için bir JSON satırı; sonunda en düşük, ortalama ve en yüksek değerlerle bir özet. `--interval SANİYE` (varsayılan 1), `--count N` (varsayılan 10; `0` durdurulana kadar sürer), `--top N` (varsayılan 3) |
| `processes` | En çok kaynak kullanan uygulamalar, Uygulamalar kutucuğundaki gibi program adına göre gruplanmış, süreç numaralarıyla. `--sort` için `cpu`, `ram`, `disk` ya da `gpu` (varsayılan `cpu`); `--top N` (varsayılan 10; `0` hepsini listeler) |
| `diagnose` | Bu bilgisayar neden yavaş? Birkaç saniye ölçer (`--seconds`) ve onu yavaşlatanları en önemlisinden başlayarak, arkalarındaki uygulamalarla listeler |
| `help [komut]` | Tüm komutlar, seçenekler ve örnekler (JSON) |
| `version` | Uygulama sürümü |

```powershell
PS> $s = .\PulseTray.exe --cli snapshot | ConvertFrom-Json
PS> $s.cpu.usage_percent, $s.memory.usage_percent, $s.disks.drives[0].temperature_c
7.4
48.2
41
PS> (.\PulseTray.exe --cli processes --sort ram --top 3 | ConvertFrom-Json).processes.name
chrome.exe
Code.exe
explorer.exe
```

Komut satırı yalnızca okur: hiçbir şeyi değiştirmez, ayar yazmaz, başka program başlatmaz ve ağa hiçbir şey göndermez. Yükler ve hızlar orandır; bu yüzden her komut `--interval` saniye arayla iki kez okur, bir anlık görüntü yaklaşık bir saniye sürer. Yüzdeler 0 ile 100 arasındadır. Bir uygulamanın `cpu_percent` değeri, Görev Yöneticisi'ndeki gibi tüm işlemcideki payıdır; `ram_bytes` ise özel çalışma kümesidir. Sıcaklık ve güç Windows'tan, sürücülerden, ekran kartı sürücüsünden ve açıksa MSI Afterburner ya da HWiNFO'dan gelir (`temperature_source` ve `power_source` hangisi olduğunu söyler). İsteğe bağlı Sensör Desteği komut satırında kullanılmaz ve hiç başlatılmaz; yalnızca onun okuyabildiği bir değer, bu bilgisayarın bildirmediği her değer gibi `null` olur. stdout'taki ASCII dışı karakterler `\uXXXX` kaçışıyla yazılır; Windows PowerShell 5.1 de doğru okur. Exe'nin kendi konsolu yoktur: kabuğun sonucu beklemesi için çıktıyı yukarıdaki gibi bir boruya verin ya da bir değişkene alın, `cmd.exe`'de ise `start /wait` kullanın. Bir `watch`'ı durdurmak için terminalde `Ctrl+C`'ye basın ya da süreci sonlandırın; sonuç o zaman o ana kadarki örnekler ve özetle birlikte `cancelled` bildirir.

## Mimari

```mermaid
flowchart LR
  subgraph rust ["Rust arka ucu (src-tauri/src)"]
    sampler["Örnekleyici iş parçacığı<br/>metrics.rs"] --> sources["sysinfo, pdh, procs, gpusensors,<br/>battery, diskhealth, wifi"]
    sampler --> history["history.rs<br/>grafik geçmişi"]
    sampler --> alerts["alerts.rs + toast.rs<br/>bildirimler"]
    lib["lib.rs<br/>pencereler, tepsi, komutlar, olaylar"] --> probes["ping.rs, fps.rs"]
    updater["crates/app-kit + app-shell<br/>denetim, indirme, kurulum"]
  end
  subgraph ui ["Svelte arayüzü (src)"]
    panel["panel: routes/+page.svelte"]
    menu["tepsi menüsü: routes/menu"]
    hud["mini gösterge: routes/hud"]
  end
  sampler -- "metrics olayı, 1 sn / 2 sn" --> panel
  lib <-- "invoke / olaylar" --> panel
  lib <--> menu
  lib <--> hud
  updater --> lib
```

Örnekleyici iş parçacığı panel (ya da gösterge) görünürken her saniye, değilken iki saniyede bir ölçer, grafik geçmişini Rust tarafında tutar ve her örneği pencerelere olay olarak yollar. Panel, sağ tık menüsü ve gösterge, kendi sayfaları olan üç web görünümüdür; ayarları ana pencere yönetir, gösterge ve tepsi menüsüne gerekenleri arka uç ve kayıtlı ayarlar üzerinden iletir. Web görünümleri uygulama durumu oluştuktan sonra yaratılır (`tauri.conf.json` içinde `"create": false`) ve gizli panelin web görünümünden bir dakika sonra belleği geri vermesi istenir.

```
pulsetray/
├── package.json  package-lock.json  vite.config.js  tsconfig.json
├── assets/icon.svg                 uygulama simgesinin kaynağı
├── scripts/collect-release.ps1     derleme çıktısını release/ klasörüne toplar, SHA256SUMS.txt yazar
├── src/                            SvelteKit arayüzü (static adapter, tek sayfa kipi)
│   ├── routes/
│   │   ├── +page.svelte            panel: başlık, kutucuklar, Ayarlar, pil geçmişi, güncelleme ekranı
│   │   ├── menu/+page.svelte       sağ tık tepsi menüsü (kendi küçük penceresi)
│   │   └── hud/+page.svelte        masaüstü mini göstergesi (kendi penceresi)
│   ├── lib/
│   │   ├── tiles/*.svelte          her kutucuk için bir bileşen
│   │   ├── metrics.svelte.ts       depo: canlı ölçümler, grafik geçmişi, gecikme durumu
│   │   ├── settings.svelte.ts      kalıcı ayarlar (tema, tasarım, kutucuklar, ayrıntılar, gösterge, uyarılar)
│   │   ├── prefs.ts  tiledetail.ts  traymenu.ts  format.ts  notes.ts   saf mantık (birim testli)
│   │   ├── i18n.ts  tr.ts          İngilizce ve Türkçe metinler
│   │   └── update.svelte.ts  caps.svelte.ts  ...
│   └── app.css  glass.css          iki görsel tasarım
├── tests/                          node --test: ayar kuralları, metinler, tepsi menüsü
├── crates/
│   ├── app-kit/                    kendini güncelleme, katılımsız kurulum, komut satırının JSON Lines çıktısı, duyurular
│   └── app-shell/                  bunun Tauri tarafı: güncelleme akışı, sürecin başı ve sonu, görev çubuğunu beklemeyen tepsi simgesi
└── src-tauri/                      Rust arka ucu ve Tauri yapılandırması
    ├── Cargo.toml  Cargo.lock  tauri.conf.json  capabilities/default.json  icons/
    └── src/
```

| Modül (`src-tauri/src`) | İşi |
|---|---|
| `lib.rs`, `main.rs` | uygulama durumu, pencereler, tepsi, genel kısayol, tüm Tauri komutları ve olayları |
| `metrics.rs` | örnekleyici: işlemci, bellek, diskler, ağ, pil, ekran kartı, Wi-Fi, işlemler tek bir `Metrics` görüntüsünde |
| `connections.rs`, `dnsnames.rs` | Bağlantılar sekmesi: TCP ve UDP tabloları ile işlemleri, DNS önbelleğinden site adları |
| `appdetail.rs` | Tüm Uygulamalar sayfasında bir uygulamanın ayrıntıları |
| `longhist.rs` | Geçmiş sayfası: diskte dakikada bir satır, 30 gün |
| `pdh.rs`, `procs.rs` | performans sayaçları (ekran kartı, disk etkinliği) ve tek sistem çağrısıyla işlem başına işlemci, bellek, disk |
| `gpusensors.rs`, `battery.rs`, `diskhealth.rs`, `wifi.rs` | ekran kartı hızları, sıcaklık, fan, güç; pil kapasitesi ve gücü; disk sağlığı; Wi-Fi |
| `extsensors.rs` | çalışan MSI Afterburner / HWiNFO'dan (paylaşımlı bellekleri) işlemci sıcaklığı ve gücü |
| `lhm.rs`, `lhmsetup.rs` | isteğe bağlı Sensör Desteği: LibreHardwareMonitor'ı okuma; indirme, görünmez kurulum ve kaldırma |
| `hardware.rs` | statik donanım bilgileri, ayrı bir iş parçacığında bir kez okunur |
| `history.rs` | grafik geçmişi, Rust tarafında tutulur, panel kapalıyken de |
| `ping.rs`, `pingstate.rs` | ICMP gecikme ölçümü ve test durum makinesi (saf mantık, birim testli) |
| `fps.rs`, `hud.rs`, `fullscreen.rs` | ETW'den FPS, mini gösterge penceresi, tam ekran algılama |
| `alerts.rs`, `toast.rs` | uyarı kuralları ve Windows bildirimleri |
| `apps.rs`, `trayicon.rs`, `batteryreport.rs`, `usage.rs`, `autostart.rs` | uygulama simgeleri ve eylemleri, canlı tepsi simgesi, `powercfg`'den pil geçmişi, günlük ağ toplamları, açılışta başlatma |
| `shell.rs` | güncellemenin ne zaman kurulabileceği ve arayüzün bundan ne duyduğu (denetim, indirme, SHA-256 doğrulaması, kurulum ve geri alma `crates/app-kit` içinde) |
| `quick.rs`, `opening.rs` | panel meşgul bilgisayarda da hemen açılır: kendi süreçlerinin önceliği ve açılış uzun sürerse kayda bir satır |
| `settle.rs` | eski bir indirmenin sürüm numaralı dosya adını `PulseTray.exe` yapar |
| `cli.rs` | komut satırı (`--cli`): aynı ölçüm koduyla `snapshot`, `watch`, `processes` (JSON Lines çıktı, seçenekler, yardım ve Ctrl+C: `crates/app-kit` içindeki `cli_io.rs`) |

## Derleme

```powershell
npm install
npm run tauri build
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\collect-release.ps1
```

`tauri build`, NSIS kurulum dosyasını (`src-tauri\target\release\bundle\nsis\`) ve `pulsetray.exe`'yi üretir. `collect-release.ps1` bunları `release\` klasörüne `PulseTray-Setup-<sürüm>.exe`, `PulseTray-<sürüm>-portable.exe` ve `SHA256SUMS.txt` olarak toplar.

Kullanıcı adınızın derlenen exe'ye girmemesi için (aksi halde cargo kayıt defteri yolları içine girer) derlemeden önce yol maskelemeyi ayarlayın (`RUSTFLAGS` boşluklardan bölünür; boşluklu yollarda onun yerine `CARGO_ENCODED_RUSTFLAGS` kullanın):

```powershell
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE\.cargo=C:\cargo --remap-path-prefix=$env:USERPROFILE\.rustup=C:\rustup --remap-path-prefix=$PWD=."
npm run tauri build
```

## Testler

```powershell
npm test                 # node --test: ayar kuralları, metinler, tepsi menüsü
npm run check            # svelte-check (Svelte ve TypeScript kodunun türleri)
cd src-tauri
cargo test               # Rust birim testleri
```

Birkaç Rust testi `#[ignore]` ile işaretlidir, çünkü gerçek donanımı okur, bildirim gösterir ya da ağ ister; bilerek çalıştırmak için `cargo test -- --ignored --nocapture`.

Komut satırının, derlenmiş bir sürüm `pulsetray.exe`'sini çalıştıran uçtan uca testleri de vardır (borular, çıkış kodları, terminal çıktısı, Ctrl+C, pencere yok, WebView2 yok, "Katılımsız" adlı kopya hiçbir şey kurmaz). `PT_CLI_EXE` exe'yi göstermedikçe atlanırlar:

```powershell
$env:PT_CLI_EXE = "$PWD\target\release\pulsetray.exe"
cargo test cli_exe -- --test-threads=1
```

## Platform notları

PulseTray bir Windows uygulamasıdır. Bazı modüllerde macOS ve Linux için dallar (açılışta başlatma, bildirimler) vardır; bunların metin çıktıları birim testlidir ama o sistemlerde hiç çalıştırılmamıştır, deneysel sayın. Proje şu haliyle başka platformlarda derlenmeyi beklemez.

## Bağımlılıklar ve lisanslar

Kaynak kod MIT lisanslıdır ([LICENSE](LICENSE)). Bağımlılıklar kendi lisanslarını korur. `cargo metadata`ya göre Windows derlemesindeki Rust kasaları izin verici lisanslarla gelir: çoğu MIT ve/veya Apache-2.0; ayrıca BSD-3-Clause, ISC, Zlib, Unicode-3.0, CDLA-Permissive-2.0 (webpki-roots) ve beş MPL-2.0 kasası (`cssparser`, `cssparser-macros`, `selectors`, `dtoa-short`, `option-ext`; Tauri getirir); GPL ya da LGPL kasası bulunmadı. Arayüz Svelte ve `@tauri-apps/api` kullanır (MIT, Apache-2.0 ya da MIT). Derleme araçlarında `lightningcss` (MPL-2.0) vardır; uygulamanın içinde gönderilmez. Microsoft WebView2 çalışma zamanı, Microsoft'un kendi koşullarıyla ayrıca dağıtılan bir bileşendir. Bu bir özettir, hukuki denetim değil: ikili dosya dağıtmadan önce tam liste için `Cargo.lock` ve `package-lock.json` dosyalarına bakın.

## Lisans

[MIT](LICENSE) © 2026 Mustafa Açık. Resmî site: https://macik.com.tr.
