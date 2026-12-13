//! Public Privacy Policy and Terms of Service pages (served at `/privacy` and `/terms`).
//! Both pages are static, self-contained HTML with no scripts.

const STYLE: &str = "body{font:16px/1.6 system-ui,-apple-system,Segoe UI,Roboto,sans-serif;max-width:760px;margin:0 auto;padding:24px 16px;background:#0f0b16;color:#ece6f5}h1,h2{color:#d8b4ff;line-height:1.25}a{color:#9ad1ff}code{background:#241a36;padding:1px 5px;border-radius:4px}li{margin:4px 0}.muted{color:#a79bbb;font-size:14px}nav a{margin-right:14px}";

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"ru\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title} · Vivian</title><style>{STYLE}</style></head><body><nav><a href=\"/\">Vivian</a><a href=\"/privacy\">Privacy Policy</a><a href=\"/terms\">Terms of Service</a><a href=\"/dashboard\">Dashboard</a></nav>{body}</body></html>"
    )
}

pub fn home_html(bot_id: u64) -> String {
    let invite = format!(
        "https://discord.com/oauth2/authorize?client_id={bot_id}&permissions={}&scope=bot%20applications.commands",
        crate::commands::invite_permission_bits()
    );
    page(
        "Vivian",
        &format!(
            r#"<h1>Vivian ✨</h1>
<p>Музыка, ИИ-помощник, приватные голосовые комнаты, модерация, экономика и сообщество — без права Administrator.</p>
<p><a href="{invite}">Добавить Vivian на сервер</a> · <a href="/dashboard">Панель управления</a> · <a href="/privacy">Privacy</a> · <a href="/terms">Terms</a></p>
<p class="muted">Vivian is running. Команды: <code>/help</code></p>"#
        ),
    )
}

pub fn privacy_html(contact: &str) -> String {
    page(
        "Privacy Policy",
        &format!(
            r#"<h1>Политика конфиденциальности / Privacy Policy</h1>
<p class="muted">Последнее обновление / Last updated: 2026-12-12 · Контакт / Contact: {contact}</p>

<h2>1. Кто мы / Who we are</h2>
<p>Vivian — Discord-бот (музыка, ИИ-помощник, сообщество, модерация, экономика, приватные голосовые комнаты). Эта политика объясняет, какие данные бот хранит и зачем. / Vivian is a Discord bot. This policy explains what data it stores and why.</p>

<h2>2. Какие данные мы храним / Data we store</h2>
<ul>
<li><b>Идентификаторы Discord</b> (ID пользователей, серверов, каналов, ролей) — чтобы команды работали на нужном сервере.</li>
<li><b>Активность:</b> количество сообщений, XP, время в голосовых каналах. <b>Текст обычных сообщений не сохраняется</b> — бот только считает активность.</li>
<li><b>Данные, которые вы вводите сами:</b> статус и настроение профиля, записи на «стене», комментарии, дни рождения, плейлисты, друзья, пары и выбор «crush», напоминания, настройки ИИ.</li>
<li><b>История диалога с ИИ</b> (ваши запросы и ответы, не более 80 последних записей на сервер) — чтобы ИИ помнил контекст. Удаляется командой <code>/forget</code>.</li>
<li><b>Экономика:</b> баланс монет, инвентарь, переводы, награды за голосование.</li>
<li><b>Модерация:</b> предупреждения и журнал действий модераторов (причина, модератор, цель).</li>
<li><b>Настройки сервера</b> из панели управления (каналы, роли, включённые модули).</li>
<li><b>Голоса top.gg:</b> ID проголосовавшего и время голоса — для наград.</li>
</ul>

<h2>3. Зачем / Purpose</h2>
<p>Только для работы функций бота. Мы не продаём данные, не используем их для рекламы и не строим рекламных профилей.</p>

<h2>4. Сторонние сервисы / Third parties</h2>
<ul>
<li><b>Провайдеры ИИ</b> (Google Gemini, Groq, DeepSeek, OpenRouter — те, что настроил владелец бота): получают текст вашего запроса к ИИ, прикреплённые к запросу изображения и — только при вызове <code>/summarize</code> — последние сообщения канала, выбранные пользователем команды. Не отправляйте ИИ личные данные.</li>
<li><b>Музыка:</b> поисковые запросы и ссылки обрабатываются через Lavalink и открытые страницы YouTube, SoundCloud, Spotify, Apple Music, Яндекс Музыки, VK.</li>
<li><b>VirusTotal</b> (по желанию администратора сервера): отправляется только хеш SHA-256 рискованных файлов (exe, zip и т.п.), сам файл не отправляется.</li>
<li><b>top.gg:</b> бот сообщает количество серверов и список команд и получает уведомления о голосах.</li>
<li><b>Discord:</b> вход в панель управления выполняется через Discord OAuth2 (scope <code>identify guilds</code>); токен хранится только в памяти сервера, сессия — в защищённой cookie.</li>
</ul>

<h2>5. Хранение и удаление / Retention and deletion</h2>
<ul>
<li><code>/forget</code> — удаляет вашу историю диалога с ИИ на текущем сервере.</li>
<li><code>/deletemydata confirm:true</code> — удаляет ваши данные Vivian на всех серверах: ИИ-историю, профиль, стену, друзей, баланс, XP, плейлисты, напоминания, голоса. Записи модерации (предупреждения и журнал) сохраняются для безопасности серверов.</li>
<li>Администратор сервера может удалить бота; данные сервера удаляются по запросу на контакт ниже.</li>
<li>Публичные профили на сайте видны только если и администратор сервера, и сам участник явно включили публикацию (<code>/profile publish</code>).</li>
</ul>

<h2>6. Дети / Children</h2>
<p>Discord разрешает пользоваться сервисом только с 13 лет (или старше, если так требует закон вашей страны). Мы сознательно не собираем данные младше этого возраста; ИИ настроен отказывать в сексуальном и опасном контенте.</p>

<h2>7. Безопасность / Security</h2>
<p>Доступ к панели управления требует права <b>Manage Server</b>; запросы защищены CSRF-токеном, строгим CSP и ограничением частоты запросов. Идёт регулярное обновление зависимостей. Ни одна система не безопасна на 100%.</p>

<h2>8. Ваши права / Your rights</h2>
<p>Вы можете запросить доступ к данным, исправление или удаление, написав на {contact}. You may request access, correction or deletion at the contact above.</p>

<h2>9. Изменения / Changes</h2>
<p>Мы можем обновлять политику; дата последнего обновления указана вверху страницы.</p>"#
        ),
    )
}

pub fn terms_html(contact: &str) -> String {
    page(
        "Terms of Service",
        &format!(
            r#"<h1>Условия использования / Terms of Service</h1>
<p class="muted">Последнее обновление / Last updated: 2026-12-12 · Контакт / Contact: {contact}</p>

<h2>1. Принятие / Acceptance</h2>
<p>Добавляя Vivian на сервер или используя её команды, вы соглашаетесь с этими условиями, <a href="https://discord.com/terms">Условиями Discord</a> и <a href="https://discord.com/guidelines">Правилами сообщества Discord</a>.</p>

<h2>2. Допустимое использование / Acceptable use</h2>
<ul>
<li>Нельзя использовать бота для спама, травли, раскрытия личных данных, незаконного, сексуального или насильственного контента.</li>
<li>Нельзя пытаться обойти ограничения, перегрузить бота, эксплуатировать ошибки экономики или получать монеты нечестным путём.</li>
<li>Музыкальные функции предназначены для личного прослушивания в голосовых каналах; вы отвечаете за соблюдение прав правообладателей и правил сервисов-источников.</li>
<li>Ответы ИИ могут быть неточными. Не полагайтесь на них в вопросах здоровья, права и финансов.</li>
</ul>

<h2>3. Контент пользователей / User content</h2>
<p>Вы отвечаете за то, что публикуете через бота (стена, статусы, названия плейлистов). Мы можем удалять контент и ограничивать доступ нарушителям.</p>

<h2>4. Виртуальная валюта / Virtual currency</h2>
<p>Монеты Vivian (и «sparks») не имеют денежной ценности, не подлежат обмену на деньги и могут быть сброшены при злоупотреблении.</p>

<h2>5. Администраторы серверов / Server administrators</h2>
<p>Администраторы отвечают за настройки бота на своём сервере и за выдачу ему только необходимых прав (право Administrator не требуется).</p>

<h2>6. Доступность и гарантии / Availability and warranty</h2>
<p>Бот предоставляется «как есть», без гарантий бесперебойной работы. Мы можем изменять или прекращать функции.</p>

<h2>7. Ограничение ответственности / Liability</h2>
<p>В пределах, допустимых законом, мы не отвечаем за косвенные убытки, потерю данных или действия модераторов серверов.</p>

<h2>8. Прекращение / Termination</h2>
<p>Мы можем ограничить доступ пользователя или сервера, нарушающих эти условия.</p>

<h2>9. Конфиденциальность / Privacy</h2>
<p>Обработка данных описана в <a href="/privacy">Политике конфиденциальности</a>.</p>"#
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_render() {
        let privacy = privacy_html("contact@example.com");
        assert!(privacy.contains("/deletemydata"));
        assert!(privacy.contains("contact@example.com"));
        assert!(terms_html("x").contains("Terms of Service"));
    }
}
