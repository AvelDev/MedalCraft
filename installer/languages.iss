; Included by medalcraft.iss. One language of the application each, named as in `LANGUAGES`
; (crates/core/src/config.rs) with "_" for "-". English is first: Setup takes the first one when it
; has no language of the system. Filipino is missing, because Inno Setup has no such file.
; “Quit” is the entry of the menu of the icon, as translated in apps/desktop/lang.
[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ar"; MessagesFile: "compiler:Languages\Arabic.isl"
Name: "bg"; MessagesFile: "compiler:Languages\Bulgarian.isl"
Name: "zh_Hant"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"
Name: "zh_Hans"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "el"; MessagesFile: "compiler:Languages\Unofficial\Greek.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "id"; MessagesFile: "compiler:Languages\Unofficial\Indonesian.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "nl"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "pt_BR"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "ro"; MessagesFile: "compiler:Languages\Unofficial\Romanian.isl"
Name: "th"; MessagesFile: "compiler:Languages\Thai.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "vi"; MessagesFile: "compiler:Languages\Unofficial\Vietnamese.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"

[CustomMessages]
en.WillClose=If MedalCraft is running, Setup will close it. A recording in progress will be saved.
en.NothingChanges=Your settings and clips stay unchanged.
en.Closing=Closing MedalCraft. Saving a recording may take a moment.
en.StillRuns=MedalCraft is still running. Close it: right-click its icon next to the clock, then “Quit”. Then try again.
en.StillRunsNothingRemoved=MedalCraft is still running, so nothing was removed. Close it and try again.
en.RemoveSettings=Remove the settings and logs too?
en.ClipsStay=Clips, recordings and screenshots stay on the disk either way.
en.SettingsLeft=Some of the settings could not be removed. They are in the folder %1.

ar.WillClose=إذا كان MedalCraft قيد التشغيل، فسيغلقه برنامج التثبيت. سيُحفظ التسجيل الجاري.
ar.NothingChanges=تبقى إعداداتك ومقاطعك دون تغيير.
ar.Closing=جارٍ إغلاق MedalCraft. قد يستغرق حفظ التسجيل لحظات.
ar.StillRuns=لا يزال MedalCraft قيد التشغيل. أغلقه: انقر بالزر الأيمن على أيقونته بجوار الساعة، ثم «إغلاق». ثم حاول مرة أخرى.
ar.StillRunsNothingRemoved=لا يزال MedalCraft قيد التشغيل، لذلك لم يُحذف شيء. أغلقه وحاول مرة أخرى.
ar.RemoveSettings=هل تريد حذف الإعدادات والسجلات أيضًا؟
ar.ClipsStay=تبقى المقاطع والتسجيلات ولقطات الشاشة على القرص في كلتا الحالتين.
ar.SettingsLeft=تعذّر حذف بعض الإعدادات. تجدها في المجلد %1.

bg.WillClose=Ако MedalCraft работи, инсталаторът ще го затвори. Текущият запис ще бъде запазен.
bg.NothingChanges=Настройките и клиповете остават без промяна.
bg.Closing=Затваряне на MedalCraft. Запазването на записа може да отнеме малко време.
bg.StillRuns=MedalCraft все още работи. Затворете го: щракнете с десния бутон върху иконата до часовника и изберете „Изход“. След това опитайте отново.
bg.StillRunsNothingRemoved=MedalCraft все още работи, затова нищо не е премахнато. Затворете го и опитайте отново.
bg.RemoveSettings=Да се премахнат ли и настройките и дневниците?
bg.ClipsStay=Клиповете, записите и екранните снимки остават на диска и в двата случая.
bg.SettingsLeft=Част от настройките не можаха да бъдат премахнати. Те са в папката %1.

zh_Hant.WillClose=如果 MedalCraft 正在執行，安裝程式會將其關閉。進行中的錄影會先儲存。
zh_Hant.NothingChanges=您的設定和剪輯不會變更。
zh_Hant.Closing=正在關閉 MedalCraft。儲存錄影可能需要一點時間。
zh_Hant.StillRuns=MedalCraft 仍在執行。請將其關閉：在時鐘旁的圖示上按一下滑鼠右鍵，選擇「結束」，然後再試一次。
zh_Hant.StillRunsNothingRemoved=MedalCraft 仍在執行，因此未移除任何項目。請將其關閉後再試一次。
zh_Hant.RemoveSettings=是否一併移除設定和記錄檔？
zh_Hant.ClipsStay=無論如何，剪輯、錄影和螢幕擷取畫面都會保留在磁碟上。
zh_Hant.SettingsLeft=部分設定無法移除，位於資料夾 %1。

zh_Hans.WillClose=如果 MedalCraft 正在运行，安装程序会将其关闭。正在进行的录制会先保存。
zh_Hans.NothingChanges=您的设置和剪辑不会改变。
zh_Hans.Closing=正在关闭 MedalCraft。保存录制内容可能需要一点时间。
zh_Hans.StillRuns=MedalCraft 仍在运行。请将其关闭：右键单击时钟旁的图标，选择“退出”，然后重试。
zh_Hans.StillRunsNothingRemoved=MedalCraft 仍在运行，因此未删除任何内容。请将其关闭后重试。
zh_Hans.RemoveSettings=是否同时删除设置和日志？
zh_Hans.ClipsStay=无论如何，剪辑、录像和截图都会保留在磁盘上。
zh_Hans.SettingsLeft=部分设置无法删除，位于文件夹 %1。

fr.WillClose=Si MedalCraft est en cours d’exécution, le programme d’installation le fermera. L’enregistrement en cours sera sauvegardé.
fr.NothingChanges=Vos paramètres et vos clips restent inchangés.
fr.Closing=Fermeture de MedalCraft. La sauvegarde d’un enregistrement peut prendre un moment.
fr.StillRuns=MedalCraft est toujours en cours d’exécution. Fermez-le : clic droit sur son icône près de l’horloge, puis « Quitter ». Réessayez ensuite.
fr.StillRunsNothingRemoved=MedalCraft est toujours en cours d’exécution, rien n’a donc été supprimé. Fermez-le et réessayez.
fr.RemoveSettings=Supprimer aussi les paramètres et les journaux ?
fr.ClipsStay=Les clips, les enregistrements et les captures d’écran restent sur le disque dans tous les cas.
fr.SettingsLeft=Certains paramètres n’ont pas pu être supprimés. Ils se trouvent dans le dossier %1.

el.WillClose=Αν το MedalCraft εκτελείται, το πρόγραμμα εγκατάστασης θα το κλείσει. Η εγγραφή σε εξέλιξη θα αποθηκευτεί.
el.NothingChanges=Οι ρυθμίσεις και τα κλιπ σας μένουν αμετάβλητα.
el.Closing=Κλείσιμο του MedalCraft. Η αποθήκευση μιας εγγραφής μπορεί να διαρκέσει λίγο.
el.StillRuns=Το MedalCraft εκτελείται ακόμη. Κλείστε το: δεξί κλικ στο εικονίδιό του δίπλα στο ρολόι και μετά «Έξοδος». Έπειτα δοκιμάστε ξανά.
el.StillRunsNothingRemoved=Το MedalCraft εκτελείται ακόμη, οπότε δεν αφαιρέθηκε τίποτα. Κλείστε το και δοκιμάστε ξανά.
el.RemoveSettings=Να αφαιρεθούν και οι ρυθμίσεις και τα αρχεία καταγραφής;
el.ClipsStay=Τα κλιπ, οι εγγραφές και τα στιγμιότυπα οθόνης μένουν στον δίσκο σε κάθε περίπτωση.
el.SettingsLeft=Ορισμένες ρυθμίσεις δεν αφαιρέθηκαν. Βρίσκονται στον φάκελο %1.

es.WillClose=Si MedalCraft está en ejecución, el instalador lo cerrará. La grabación en curso se guardará.
es.NothingChanges=Tu configuración y tus clips no cambian.
es.Closing=Cerrando MedalCraft. Guardar una grabación puede tardar un momento.
es.StillRuns=MedalCraft sigue en ejecución. Ciérralo: haz clic con el botón derecho en su icono junto al reloj y elige «Salir». Después, inténtalo de nuevo.
es.StillRunsNothingRemoved=MedalCraft sigue en ejecución, así que no se ha eliminado nada. Ciérralo e inténtalo de nuevo.
es.RemoveSettings=¿Eliminar también la configuración y los registros?
es.ClipsStay=Los clips, las grabaciones y las capturas de pantalla permanecen en el disco en cualquier caso.
es.SettingsLeft=No se pudo eliminar parte de la configuración. Está en la carpeta %1.

id.WillClose=Jika MedalCraft sedang berjalan, penginstal akan menutupnya. Rekaman yang sedang berlangsung akan disimpan.
id.NothingChanges=Pengaturan dan klip Anda tidak berubah.
id.Closing=Menutup MedalCraft. Menyimpan rekaman mungkin perlu waktu sebentar.
id.StillRuns=MedalCraft masih berjalan. Tutup dengan mengeklik kanan ikonnya di samping jam, lalu “Keluar”. Setelah itu coba lagi.
id.StillRunsNothingRemoved=MedalCraft masih berjalan, jadi tidak ada yang dihapus. Tutup lalu coba lagi.
id.RemoveSettings=Hapus juga pengaturan dan log?
id.ClipsStay=Klip, rekaman, dan tangkapan layar tetap ada di disk apa pun pilihan Anda.
id.SettingsLeft=Sebagian pengaturan tidak dapat dihapus. Letaknya di folder %1.

ja.WillClose=MedalCraft が実行中の場合、セットアップが終了させます。進行中の録画は保存されます。
ja.NothingChanges=設定とクリップは変更されません。
ja.Closing=MedalCraft を終了しています。録画の保存に少し時間がかかる場合があります。
ja.StillRuns=MedalCraft がまだ実行中です。時計の横のアイコンを右クリックし、「終了」を選んで閉じてから、もう一度お試しください。
ja.StillRunsNothingRemoved=MedalCraft がまだ実行中のため、何も削除されていません。終了してからもう一度お試しください。
ja.RemoveSettings=設定とログも削除しますか？
ja.ClipsStay=どちらを選んでも、クリップ、録画、スクリーンショットはディスクに残ります。
ja.SettingsLeft=一部の設定を削除できませんでした。フォルダー %1 にあります。

ko.WillClose=MedalCraft가 실행 중이면 설치 프로그램이 종료합니다. 진행 중인 녹화는 저장됩니다.
ko.NothingChanges=설정과 클립은 그대로 유지됩니다.
ko.Closing=MedalCraft를 종료하는 중입니다. 녹화를 저장하는 데 잠시 걸릴 수 있습니다.
ko.StillRuns=MedalCraft가 아직 실행 중입니다. 시계 옆의 아이콘을 마우스 오른쪽 버튼으로 클릭하고 “종료”를 선택한 다음 다시 시도하세요.
ko.StillRunsNothingRemoved=MedalCraft가 아직 실행 중이어서 아무것도 제거하지 않았습니다. 종료한 후 다시 시도하세요.
ko.RemoveSettings=설정과 로그도 제거할까요?
ko.ClipsStay=어떤 경우에도 클립, 녹화 파일, 스크린샷은 디스크에 남습니다.
ko.SettingsLeft=일부 설정을 제거하지 못했습니다. %1 폴더에 있습니다.

nl.WillClose=Als MedalCraft actief is, sluit het installatieprogramma het af. Een lopende opname wordt opgeslagen.
nl.NothingChanges=Je instellingen en clips blijven ongewijzigd.
nl.Closing=MedalCraft wordt afgesloten. Het opslaan van een opname kan even duren.
nl.StillRuns=MedalCraft is nog actief. Sluit het af: klik met de rechtermuisknop op het pictogram naast de klok en kies ‘Afsluiten’. Probeer het daarna opnieuw.
nl.StillRunsNothingRemoved=MedalCraft is nog actief, dus er is niets verwijderd. Sluit het af en probeer het opnieuw.
nl.RemoveSettings=Ook de instellingen en logboeken verwijderen?
nl.ClipsStay=Clips, opnamen en schermafbeeldingen blijven in beide gevallen op de schijf staan.
nl.SettingsLeft=Een deel van de instellingen kon niet worden verwijderd. Ze staan in de map %1.

de.WillClose=Falls MedalCraft läuft, beendet das Setup es. Eine laufende Aufnahme wird gespeichert.
de.NothingChanges=Deine Einstellungen und Clips bleiben unverändert.
de.Closing=MedalCraft wird beendet. Das Speichern einer Aufnahme kann einen Moment dauern.
de.StillRuns=MedalCraft läuft noch. Beende es: Rechtsklick auf das Symbol neben der Uhr, dann „Beenden“. Versuche es danach erneut.
de.StillRunsNothingRemoved=MedalCraft läuft noch, daher wurde nichts entfernt. Beende es und versuche es erneut.
de.RemoveSettings=Auch die Einstellungen und Protokolle entfernen?
de.ClipsStay=Clips, Aufnahmen und Screenshots bleiben in jedem Fall auf dem Datenträger.
de.SettingsLeft=Ein Teil der Einstellungen konnte nicht entfernt werden. Sie liegen im Ordner %1.

pl.WillClose=Jeśli MedalCraft działa, instalator go zamknie. Trwające nagranie zostanie zapisane.
pl.NothingChanges=Ustawienia i klipy zostaną bez zmian.
pl.Closing=Zamykanie MedalCraft. Zapis nagrania może chwilę potrwać.
pl.StillRuns=MedalCraft nadal działa. Zamknij go: prawy przycisk na ikonie obok zegara, „Zakończ”. Potem spróbuj ponownie.
pl.StillRunsNothingRemoved=MedalCraft nadal działa, więc nic nie usunięto. Zamknij go i spróbuj ponownie.
pl.RemoveSettings=Usunąć też ustawienia i logi?
pl.ClipsStay=Klipy, nagrania i zrzuty ekranu zostaną na dysku w każdym przypadku.
pl.SettingsLeft=Części ustawień nie udało się usunąć. Są w folderze %1.

pt_BR.WillClose=Se o MedalCraft estiver em execução, o instalador vai fechá-lo. A gravação em andamento será salva.
pt_BR.NothingChanges=Suas configurações e seus clipes não mudam.
pt_BR.Closing=Fechando o MedalCraft. Salvar uma gravação pode demorar um pouco.
pt_BR.StillRuns=O MedalCraft ainda está em execução. Feche-o: clique com o botão direito no ícone ao lado do relógio e escolha “Sair”. Depois, tente novamente.
pt_BR.StillRunsNothingRemoved=O MedalCraft ainda está em execução, então nada foi removido. Feche-o e tente novamente.
pt_BR.RemoveSettings=Remover também as configurações e os registros?
pt_BR.ClipsStay=Clipes, gravações e capturas de tela permanecem no disco em qualquer caso.
pt_BR.SettingsLeft=Não foi possível remover parte das configurações. Elas estão na pasta %1.

ru.WillClose=Если MedalCraft запущен, программа установки закроет его. Текущая запись будет сохранена.
ru.NothingChanges=Настройки и клипы останутся без изменений.
ru.Closing=Закрытие MedalCraft. Сохранение записи может занять некоторое время.
ru.StillRuns=MedalCraft всё ещё работает. Закройте его: щёлкните правой кнопкой мыши по значку рядом с часами и выберите «Выход». Затем повторите попытку.
ru.StillRunsNothingRemoved=MedalCraft всё ещё работает, поэтому ничего не удалено. Закройте его и повторите попытку.
ru.RemoveSettings=Удалить также настройки и журналы?
ru.ClipsStay=Клипы, записи и снимки экрана в любом случае останутся на диске.
ru.SettingsLeft=Часть настроек не удалось удалить. Они находятся в папке %1.

ro.WillClose=Dacă MedalCraft rulează, programul de instalare îl va închide. Înregistrarea în curs va fi salvată.
ro.NothingChanges=Setările și clipurile tale rămân neschimbate.
ro.Closing=Se închide MedalCraft. Salvarea unei înregistrări poate dura puțin.
ro.StillRuns=MedalCraft încă rulează. Închide-l: clic dreapta pe pictograma de lângă ceas, apoi „Ieșire”. Încearcă apoi din nou.
ro.StillRunsNothingRemoved=MedalCraft încă rulează, așa că nu s-a eliminat nimic. Închide-l și încearcă din nou.
ro.RemoveSettings=Elimini și setările și jurnalele?
ro.ClipsStay=Clipurile, înregistrările și capturile de ecran rămân pe disc în orice caz.
ro.SettingsLeft=O parte din setări nu a putut fi eliminată. Se află în dosarul %1.

th.WillClose=หาก MedalCraft กำลังทำงานอยู่ ตัวติดตั้งจะปิดให้ การบันทึกที่กำลังดำเนินอยู่จะถูกบันทึกไว้
th.NothingChanges=การตั้งค่าและคลิปของคุณจะไม่เปลี่ยนแปลง
th.Closing=กำลังปิด MedalCraft การบันทึกไฟล์อาจใช้เวลาสักครู่
th.StillRuns=MedalCraft ยังทำงานอยู่ ปิดโดยคลิกขวาที่ไอคอนข้างนาฬิกาแล้วเลือก “ออก” จากนั้นลองอีกครั้ง
th.StillRunsNothingRemoved=MedalCraft ยังทำงานอยู่ จึงยังไม่ได้ลบอะไร ปิดโปรแกรมแล้วลองอีกครั้ง
th.RemoveSettings=ลบการตั้งค่าและไฟล์บันทึกการทำงานด้วยหรือไม่
th.ClipsStay=คลิป วิดีโอที่บันทึก และภาพหน้าจอจะยังอยู่ในดิสก์ไม่ว่าจะเลือกแบบใด
th.SettingsLeft=ลบการตั้งค่าบางส่วนไม่ได้ ไฟล์อยู่ในโฟลเดอร์ %1

tr.WillClose=MedalCraft çalışıyorsa kurulum onu kapatır. Süren kayıt kaydedilir.
tr.NothingChanges=Ayarların ve kliplerin değişmeden kalır.
tr.Closing=MedalCraft kapatılıyor. Kaydın saklanması biraz sürebilir.
tr.StillRuns=MedalCraft hâlâ çalışıyor. Kapatmak için saatin yanındaki simgeye sağ tıkla ve “Çıkış”ı seç. Ardından tekrar dene.
tr.StillRunsNothingRemoved=MedalCraft hâlâ çalıştığı için hiçbir şey kaldırılmadı. Kapatıp tekrar dene.
tr.RemoveSettings=Ayarlar ve günlükler de kaldırılsın mı?
tr.ClipsStay=Klipler, kayıtlar ve ekran görüntüleri her durumda diskte kalır.
tr.SettingsLeft=Ayarların bir kısmı kaldırılamadı. %1 klasöründeler.

vi.WillClose=Nếu MedalCraft đang chạy, trình cài đặt sẽ đóng ứng dụng. Bản ghi đang thực hiện sẽ được lưu.
vi.NothingChanges=Cài đặt và clip của bạn không thay đổi.
vi.Closing=Đang đóng MedalCraft. Việc lưu bản ghi có thể mất một lúc.
vi.StillRuns=MedalCraft vẫn đang chạy. Hãy đóng ứng dụng: nhấp chuột phải vào biểu tượng cạnh đồng hồ rồi chọn “Thoát”. Sau đó thử lại.
vi.StillRunsNothingRemoved=MedalCraft vẫn đang chạy nên chưa gỡ bỏ gì. Hãy đóng ứng dụng rồi thử lại.
vi.RemoveSettings=Gỡ bỏ cả cài đặt và nhật ký?
vi.ClipsStay=Clip, bản ghi và ảnh chụp màn hình vẫn còn trên ổ đĩa trong mọi trường hợp.
vi.SettingsLeft=Không thể gỡ bỏ một phần cài đặt. Chúng nằm trong thư mục %1.

it.WillClose=Se MedalCraft è in esecuzione, il programma di installazione lo chiuderà. La registrazione in corso verrà salvata.
it.NothingChanges=Le impostazioni e le clip restano invariate.
it.Closing=Chiusura di MedalCraft. Il salvataggio di una registrazione può richiedere qualche istante.
it.StillRuns=MedalCraft è ancora in esecuzione. Chiudilo: fai clic con il pulsante destro sull’icona accanto all’orologio e scegli “Esci”. Poi riprova.
it.StillRunsNothingRemoved=MedalCraft è ancora in esecuzione, quindi non è stato rimosso nulla. Chiudilo e riprova.
it.RemoveSettings=Rimuovere anche le impostazioni e i registri?
it.ClipsStay=Clip, registrazioni e screenshot restano comunque sul disco.
it.SettingsLeft=Non è stato possibile rimuovere parte delle impostazioni. Si trovano nella cartella %1.
