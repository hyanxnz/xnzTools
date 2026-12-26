use crate::dev::timestamp::{relative, show, time_zone};
use croner::describe::{English, Language};
use croner::parser::CronParser;
use jiff::ZonedDateTime;
use xnz_core::{Category, Diagnostic, Param, Params, Registry, Result, TextOut, ToolSpec};

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.cron", Category::Dev).params(vec![
            Param::select("locale", &["en", "pt-BR"], "en"),
            Param::text("time_zone", ""),
            Param::int("count", 1, 100, 10).advanced(),
        ]),
        run,
    );
}

fn run(input: &str, p: &Params) -> Result<TextOut> {
    let mut lines = input.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'));
    let Some((n, line)) = lines.next() else { return Ok(TextOut::default()) };
    let zone = time_zone(p, "time_zone")?;
    let at = |line, message: String| Diagnostic { line, column: 1, message };
    let (pattern, command) = split_command(line);
    let cron = match CronParser::new().parse(&pattern) {
        Ok(c) => c,
        Err(e) => {
            let message = e.to_string();
            return Ok(TextOut { diagnostics: vec![at(n + 1, message)], ..Default::default() });
        }
    };
    let now = ZonedDateTime::now().with_time_zone(zone);
    let mut out = TextOut::default().fact("description", describe(&cron, p.str("locale")));
    if let Some(c) = command {
        out = out.fact("command", c);
    }
    let runs: Vec<ZonedDateTime> = cron.iter_after(now.clone()).take(p.u32("count") as usize).collect();
    match runs.first() {
        Some(next) => out = out.fact("next_run", relative(next.timestamp().as_second() - now.timestamp().as_second())),
        None => out.diagnostics.push(at(n + 1, "This schedule never runs again".into())),
    }
    out.text = runs.iter().map(show).collect::<Vec<_>>().join("\n");
    if let Some((extra, _)) = lines.next() {
        out.diagnostics.push(at(extra + 1, "Only the first schedule is explained".into()));
    }
    Ok(out)
}

/// Lines copied from a crontab end with the command to run.
fn split_command(line: &str) -> (String, Option<String>) {
    let words: Vec<&str> = line.split_whitespace().collect();
    let is_field = |w: &str| w.chars().all(|c| c.is_ascii_digit() || "*/,-?#LW+".contains(c)) || is_names(w);
    let fields = if line.trim_start().starts_with('@') { 1 } else { words.iter().take_while(|w| is_field(w)).count().min(7) };
    if fields < words.len() && (fields == 1 || fields >= 5) {
        return (words[..fields].join(" "), Some(words[fields..].join(" ")));
    }
    (words.join(" "), None)
}

/// `MON-FRI`, `JAN,DEC`.
fn is_names(w: &str) -> bool {
    const NAMES: &str = "SUN MON TUE WED THU FRI SAT JAN FEB MAR APR MAY JUN JUL AUG SEP OCT NOV DEC";
    w.split(['-', ',', '/', '#']).all(|part| {
        let part = part.trim_end_matches(['L', 'l']);
        part.bytes().all(|b| b.is_ascii_digit()) || NAMES.split(' ').any(|n| n.eq_ignore_ascii_case(part))
    })
}

fn describe(cron: &croner::Cron, locale: &str) -> String {
    if locale == "pt-BR" {
        return cron
            .describe_lang(Portuguese)
            .replace("toda segunda-feira, terça-feira, quarta-feira, quinta-feira e sexta-feira", "de segunda a sexta-feira")
            .replace("todo domingo e sábado", "todo sábado e domingo");
    }
    let s = cron
        .describe_lang(English)
        .replace("on Monday, Tuesday, Wednesday, Thursday, and Friday", "Monday through Friday")
        .replace("on Sunday and Saturday", "on Saturday and Sunday");
    match s.strip_prefix("At every ") {
        Some(rest) => format!("Every {rest}"),
        None => s,
    }
}

struct Portuguese;

/// "1" or "1, 2 e 5-7" -> singular or plural noun, with ranges spelled out.
fn numbered(one: &str, many: &str, s: &str) -> String {
    if s.bytes().all(|b| b.is_ascii_digit()) { format!("{one} {s}") } else { format!("{many} {}", s.replace('-', " a ")) }
}

fn is_masculine(day: &str) -> bool {
    day.starts_with("sábado") || day.starts_with("domingo")
}

impl Language for Portuguese {
    fn every_minute(&self) -> &'static str {
        "a cada minuto"
    }
    fn every_second_phrase(&self) -> &'static str {
        "a cada segundo"
    }
    fn every_x_minutes(&self, n: u16) -> String {
        format!("a cada {n} minutos")
    }
    fn every_x_seconds(&self, n: u16) -> String {
        format!("a cada {n} segundos")
    }
    fn every_x_hours(&self, n: u16) -> String {
        format!("a cada {n} horas")
    }
    fn every_minute_of_every_x_hours(&self, n: u16) -> String {
        format!("a cada minuto, a cada {n} horas")
    }
    fn every_x_months(&self, n: u16) -> String {
        format!("a cada {n} meses")
    }
    fn every_x_years(&self, n: u16) -> String {
        format!("a cada {n} anos")
    }
    fn every_x_years_from(&self, n: u16, from: u16, to: Option<u16>) -> String {
        match to {
            Some(to) => format!("a cada {n} anos de {from} a {to}"),
            None => format!("a cada {n} anos a partir de {from}"),
        }
    }
    fn at_time(&self, time: &str) -> String {
        format!("{} {time}", if time.starts_with("01") { "à" } else { "às" })
    }
    fn at_time_and_every_x_seconds(&self, time: &str, n: u16) -> String {
        format!("{}, a cada {n} segundos", self.at_time(time))
    }
    fn at_time_at_second(&self, time: &str, second: &str) -> String {
        format!("{}, {}", self.at_time(time), self.second_phrase(second))
    }
    fn at_phrase(&self, phrase: &str) -> String {
        phrase.into()
    }
    fn on_phrase(&self, phrase: &str) -> String {
        let first = phrase.split([' ', ',']).next().unwrap_or("");
        let article = match first {
            "dias" => "nos",
            "primeira" | "segunda" | "terceira" | "quarta" | "quinta" | "última" => "na",
            f if f.ends_with("-feira") => "toda",
            f if is_masculine(f) => "todo",
            _ => "no",
        };
        format!("{article} {phrase}")
    }
    fn in_phrase(&self, phrase: &str) -> String {
        if phrase.starts_with("a cada") { phrase.into() } else { format!("em {phrase}") }
    }
    fn second_phrase(&self, s: &str) -> String {
        numbered("no segundo", "nos segundos", s)
    }
    fn minute_phrase(&self, s: &str) -> String {
        numbered("no minuto", "nos minutos", s)
    }
    fn minute_past_every_hour_phrase(&self, s: &str) -> String {
        format!("{s} de cada hora")
    }
    fn hour_phrase(&self, s: &str) -> String {
        numbered("na hora", "nas horas", s)
    }
    fn past_hour_phrase(&self, s: &str) -> String {
        self.hour_phrase(s)
    }
    fn every_past_phrase(&self, every: &str, hours: &str) -> String {
        format!("{every} {hours}")
    }
    fn year_phrase(&self, s: &str) -> String {
        s.replace('-', " a ")
    }
    fn day_phrase(&self, s: &str) -> String {
        numbered("dia", "dias", s)
    }
    fn the_last_day_of_the_month(&self) -> &'static str {
        "último dia do mês"
    }
    fn the_last_working_day_of_the_month(&self) -> &'static str {
        "último dia útil do mês"
    }
    fn the_weekday_nearest_day(&self, day: &str) -> String {
        format!("dia útil mais próximo do {}", numbered("dia", "dias", day))
    }
    fn the_last_weekday_of_the_month(&self, day: &str) -> String {
        format!("{} {day} do mês", if is_masculine(day) { "último" } else { "última" })
    }
    fn the_nth_weekday_of_the_month(&self, n: u8, day: &str) -> String {
        let (f, m) = match n {
            1 => ("primeira", "primeiro"),
            2 => ("segunda", "segundo"),
            3 => ("terceira", "terceiro"),
            4 => ("quarta", "quarto"),
            _ => ("quinta", "quinto"),
        };
        format!("{} {day} do mês", if is_masculine(day) { m } else { f })
    }
    fn dom_and_dow_if_also(&self, dow: &str) -> String {
        format!("se também for {dow}")
    }
    fn dom_and_dow_if_also_one_of(&self, dow: &str) -> String {
        format!("se também for um destes dias: {dow}")
    }
    fn list_conjunction_and(&self) -> &'static str {
        "e"
    }
    fn list_conjunction_or(&self) -> &'static str {
        "ou"
    }
    fn list_conjunction_and_comma(&self) -> &'static str {
        " e"
    }
    fn day_of_week_names(&self) -> [&'static str; 7] {
        ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"]
    }
    fn month_names(&self) -> [&'static str; 12] {
        [
            "janeiro",
            "fevereiro",
            "março",
            "abril",
            "maio",
            "junho",
            "julho",
            "agosto",
            "setembro",
            "outubro",
            "novembro",
            "dezembro",
        ]
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{fact, run};
    use serde_json::json;

    fn explain(s: &str, locale: &str) -> String {
        let out = run("dev.cron", s, json!({"locale": locale, "time_zone": "UTC"}));
        assert!(out.diagnostics.is_empty(), "{s}: {:?}", out.diagnostics);
        fact(&out, "description").to_owned()
    }

    #[test]
    fn describes_in_portuguese() {
        for (s, want) in [
            ("* * * * *", "A cada minuto."),
            ("*/15 * * * *", "A cada 15 minutos."),
            ("0 14 * * *", "Às 14:00."),
            ("30 1 * * *", "À 01:30."),
            ("0 9 * * 1-5", "Às 09:00, de segunda a sexta-feira."),
            ("0 9 * * MON,WED", "Às 09:00, toda segunda-feira e quarta-feira."),
            ("0 0 1 * *", "Às 00:00, no dia 1."),
            ("0 0 1,15 1 *", "Às 00:00, nos dias 1 e 15, em janeiro."),
            ("0 8 * * 0,6", "Às 08:00, todo sábado e domingo."),
            ("0 0 L * *", "Às 00:00, no último dia do mês."),
            ("0 10 * * 1#1", "Às 10:00, na primeira segunda-feira do mês."),
            ("0 */2 * * *", "No minuto 0, a cada 2 horas."),
            ("5 * * * *", "No minuto 5 de cada hora."),
            ("* 9-17 * * *", "A cada minuto nas horas 9 a 17."),
            ("0 0 1 */3 *", "Às 00:00, no dia 1, a cada 3 meses."),
            ("*/10 * * * * *", "A cada 10 segundos."),
            ("@daily", "Às 00:00."),
        ] {
            assert_eq!(explain(s, "pt-BR"), want, "{s}");
        }
    }

    #[test]
    fn describes_in_english() {
        assert_eq!(explain("*/15 * * * *", "en"), "Every 15 minutes.");
        assert_eq!(explain("0 9 * * 1-5", "en"), "At 09:00, Monday through Friday.");
    }

    #[test]
    fn next_runs_respect_the_zone() {
        let out = run("dev.cron", "30 9 * * *", json!({"time_zone": "America/Sao_Paulo"}));
        let lines: Vec<&str> = out.text.lines().collect();
        assert_eq!(lines.len(), 10);
        assert!(lines.is_sorted() && lines.iter().all(|l| l.ends_with(" 09:30:00 -03:00")), "{lines:?}");
    }

    #[test]
    fn crontab_lines_and_mistakes() {
        let out = run("dev.cron", "# backup\n0 3 * * * /usr/bin/backup --all\n", json!({}));
        assert_eq!(fact(&out, "command"), "/usr/bin/backup --all");
        for s in ["61 * * * *", "* * *", "a b c d e", "é", "0 0 30 2 *"] {
            assert!(!run("dev.cron", s, json!({})).diagnostics.is_empty(), "{s}");
        }
        assert!(run("dev.cron", "", json!({})).facts.is_empty());
    }
}
