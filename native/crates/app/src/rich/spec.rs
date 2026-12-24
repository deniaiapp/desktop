//! What an interactive block says (`lib/intelligent-ui/schema.ts`): the JSON of
//! a ```ui fence, with the web's limits. Anything else stays a code block.

use std::collections::HashSet;

use serde::Deserialize;

use super::expression::Expression;

const MAX_LENGTH: usize = 40_000;

#[derive(Debug, Deserialize)]
pub struct Spec {
    pub title: Option<String>,
    pub description: Option<String>,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Body {
    Chart(Chart),
    Stats { items: Vec<Stat> },
    Checklist { items: Vec<Task> },
    Actions { items: Vec<Action> },
    Calculator(Calculator),
    Timeline { items: Vec<Event> },
    Comparison(Comparison),
    Table(Table),
    Cards { items: Vec<Card> },
    Tabs { tabs: Vec<Tab> },
    Form(Form),
    Quiz { questions: Vec<Question> },
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Area,
    Pie,
    Donut,
}

impl ChartKind {
    pub fn is_round(self) -> bool {
        matches!(self, Self::Pie | Self::Donut)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chart {
    #[serde(default)]
    pub kind: ChartKind,
    pub labels: Vec<String>,
    pub series: Vec<Series>,
    #[serde(default)]
    pub stacked: bool,
    #[serde(default)]
    pub value_prefix: String,
    #[serde(default)]
    pub value_suffix: String,
}

#[derive(Debug, Deserialize)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Sentiment {
    Positive,
    Negative,
    Neutral,
}

#[derive(Debug, Deserialize)]
pub struct Stat {
    pub label: String,
    pub value: Cell,
    pub change: Option<String>,
    pub sentiment: Option<Sentiment>,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Cell {
    Flag(bool),
    Number(f64),
    Text(String),
    Empty,
}

#[derive(Debug, Deserialize)]
pub struct Task {
    pub label: String,
    pub detail: Option<String>,
    #[serde(default)]
    pub checked: bool,
}

#[derive(Debug, Deserialize)]
pub struct Action {
    pub label: String,
    pub prompt: Option<String>,
    pub copy: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Calculator {
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    #[default]
    Number,
    Slider,
    Stepper,
    Select,
}

#[derive(Debug, Deserialize)]
pub struct Input {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub control: Control,
    pub value: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub options: Option<Vec<Choice>>,
}

#[derive(Debug, Deserialize)]
pub struct Choice {
    pub label: String,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NumberStyle {
    #[default]
    Number,
    Currency,
    Percent,
}

#[derive(Debug, Default, Deserialize)]
pub struct Format {
    #[serde(default)]
    pub format: NumberStyle,
    pub currency: Option<String>,
    pub decimals: Option<f64>,
    pub unit: Option<String>,
}

impl Format {
    pub fn decimals(&self) -> Option<usize> {
        self.decimals.map(|decimals| decimals as usize)
    }
}

#[derive(Debug, Deserialize)]
pub struct Output {
    pub label: String,
    pub formula: String,
    #[serde(default)]
    pub highlight: bool,
    #[serde(flatten)]
    pub format: Format,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Progress {
    Done,
    Current,
    #[default]
    Upcoming,
}

#[derive(Debug, Deserialize)]
pub struct Event {
    pub title: String,
    pub time: Option<String>,
    pub detail: Option<String>,
    #[serde(default)]
    pub status: Progress,
}

#[derive(Debug, Deserialize)]
pub struct Comparison {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
}

#[derive(Debug, Deserialize)]
pub struct Column {
    pub name: String,
    pub badge: Option<String>,
    pub summary: Option<String>,
    #[serde(default)]
    pub highlight: bool,
}

#[derive(Debug, Deserialize)]
pub struct Row {
    pub label: String,
    pub values: Vec<Cell>,
}

#[derive(Debug, Deserialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Deserialize)]
pub struct Card {
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub badge: Option<String>,
    pub prompt: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Tab {
    pub label: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Form {
    pub fields: Vec<Field>,
    pub submit_label: Option<String>,
    pub prompt: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    #[default]
    Text,
    Textarea,
    Number,
    Select,
}

#[derive(Debug, Deserialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub input: FieldKind,
    pub options: Option<Vec<String>>,
    pub placeholder: Option<String>,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Deserialize)]
pub struct Question {
    pub question: String,
    pub choices: Vec<String>,
    answer: f64,
    pub explanation: Option<String>,
}

impl Question {
    pub fn answer(&self) -> usize {
        self.answer as usize
    }
}

// ---- Limits ---------------------------------------------------------------------------------

/// Length as JavaScript counts it.
fn length(value: &str) -> usize {
    value.encode_utf16().count()
}

/// A string that must say something.
fn text(value: &str, max: usize) -> bool {
    length(value) <= max && !value.trim().is_empty()
}

fn optional(value: &Option<String>, max: usize) -> bool {
    value.as_deref().is_none_or(|value| length(value) <= max)
}

fn count<T>(items: &[T], min: usize, max: usize) -> bool {
    (min..=max).contains(&items.len())
}

fn cell(value: &Cell) -> bool {
    !matches!(value, Cell::Text(value) if length(value) > 200)
}

/// A web address, when there is one.
fn address(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|value| {
        length(value) <= 2000
            && url::Url::parse(value).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
    })
}

fn identifier(value: &str) -> bool {
    value.len() <= 40
        && value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn whole(value: f64, max: f64) -> bool {
    value.fract() == 0. && (0. ..=max).contains(&value)
}

/// The `{name}`s of a form's prompt with the text around them.
pub enum Piece<'a> {
    Text(&'a str),
    Field(&'a str),
}

pub fn pieces(prompt: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut rest = prompt;
    let mut from = 0;
    while let Some(open) = rest[from..].find('{').map(|at| at + from) {
        let name = &rest[open + 1..];
        let end = name
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(name.len());
        if end > 0 && name[end..].starts_with('}') {
            pieces.push(Piece::Text(&rest[..open]));
            pieces.push(Piece::Field(&name[..end]));
            rest = &name[end + 1..];
            from = 0;
        } else {
            from = open + 1;
        }
    }
    pieces.push(Piece::Text(rest));
    pieces
}

impl Spec {
    pub fn parse(source: &str) -> Option<Self> {
        if length(source) > MAX_LENGTH {
            return None;
        }
        let spec: Self = serde_json::from_str(source).ok()?;
        spec.is_valid().then_some(spec)
    }

    fn is_valid(&self) -> bool {
        optional(&self.title, 120) && optional(&self.description, 400) && self.body.is_valid()
    }
}

impl Body {
    fn is_valid(&self) -> bool {
        match self {
            Self::Chart(chart) => {
                count(&chart.labels, 1, 48)
                    && chart.labels.iter().all(|label| text(label, 60))
                    && count(&chart.series, 1, 6)
                    && chart.series.iter().all(|series| {
                        text(&series.name, 60) && series.values.len() == chart.labels.len()
                    })
                    && length(&chart.value_prefix) <= 8
                    && length(&chart.value_suffix) <= 12
                    && !(chart.kind.is_round()
                        && chart.series[0].values.iter().any(|value| *value < 0.))
            }
            Self::Stats { items } => {
                count(items, 1, 6)
                    && items.iter().all(|item| {
                        text(&item.label, 60)
                            && match &item.value {
                                Cell::Text(value) => text(value, 40),
                                Cell::Number(_) => true,
                                _ => false,
                            }
                            && optional(&item.change, 40)
                            && optional(&item.detail, 120)
                    })
            }
            Self::Checklist { items } => {
                count(items, 1, 40)
                    && items
                        .iter()
                        .all(|item| text(&item.label, 200) && optional(&item.detail, 200))
            }
            Self::Actions { items } => {
                count(items, 1, 6)
                    && items.iter().all(|item| {
                        let kinds = [&item.prompt, &item.copy, &item.url];
                        text(&item.label, 60)
                            && optional(&item.prompt, 1000)
                            && optional(&item.copy, 4000)
                            && address(&item.url)
                            && kinds
                                .into_iter()
                                .flatten()
                                .filter(|value| !value.is_empty())
                                .count()
                                == 1
                    })
            }
            Self::Calculator(calculator) => calculator.is_valid(),
            Self::Timeline { items } => {
                count(items, 1, 24)
                    && items.iter().all(|item| {
                        text(&item.title, 120)
                            && optional(&item.time, 40)
                            && optional(&item.detail, 400)
                    })
            }
            Self::Comparison(comparison) => {
                count(&comparison.columns, 2, 4)
                    && comparison.columns.iter().all(|column| {
                        text(&column.name, 60)
                            && optional(&column.badge, 30)
                            && optional(&column.summary, 200)
                    })
                    && count(&comparison.rows, 1, 24)
                    && comparison.rows.iter().all(|row| {
                        text(&row.label, 80)
                            && row.values.len() == comparison.columns.len()
                            && row.values.iter().all(cell)
                    })
            }
            Self::Table(table) => {
                count(&table.columns, 1, 8)
                    && table.columns.iter().all(|column| text(column, 60))
                    && count(&table.rows, 1, 200)
                    && table
                        .rows
                        .iter()
                        .all(|row| row.len() == table.columns.len() && row.iter().all(cell))
            }
            Self::Cards { items } => {
                count(items, 1, 9)
                    && items.iter().all(|item| {
                        text(&item.title, 80)
                            && optional(&item.subtitle, 80)
                            && optional(&item.description, 300)
                            && optional(&item.badge, 30)
                            && optional(&item.prompt, 1000)
                            && address(&item.url)
                    })
            }
            Self::Tabs { tabs } => {
                count(tabs, 2, 8)
                    && tabs
                        .iter()
                        .all(|tab| text(&tab.label, 40) && text(&tab.content, 4000))
            }
            Self::Form(form) => form.is_valid(),
            Self::Quiz { questions } => {
                count(questions, 1, 10)
                    && questions.iter().all(|question| {
                        text(&question.question, 300)
                            && count(&question.choices, 2, 6)
                            && question.choices.iter().all(|choice| text(choice, 160))
                            && whole(question.answer, question.choices.len() as f64 - 1.)
                            && optional(&question.explanation, 400)
                    })
            }
        }
    }
}

impl Calculator {
    fn is_valid(&self) -> bool {
        let mut ids = HashSet::new();
        count(&self.inputs, 1, 8)
            && self.inputs.iter().all(|input| {
                identifier(&input.id)
                    && ids.insert(input.id.as_str())
                    && text(&input.label, 60)
                    && input.step.is_none_or(|step| step > 0.)
                    && optional(&input.unit, 16)
                    && match &input.options {
                        Some(options) => {
                            count(options, 2, 12)
                                && options.iter().all(|option| text(&option.label, 60))
                        }
                        None => input.control != Control::Select,
                    }
            })
            && count(&self.outputs, 1, 16)
            && self.outputs.iter().all(|output| {
                let format = &output.format;
                text(&output.label, 60)
                    && text(&output.formula, 500)
                    && format.currency.as_deref().is_none_or(|code| {
                        code.len() == 3 && code.bytes().all(|byte| byte.is_ascii_uppercase())
                    })
                    && format.decimals.is_none_or(|decimals| whole(decimals, 6.))
                    && optional(&format.unit, 16)
                    && Expression::parse(&output.formula).is_some_and(|formula| {
                        formula
                            .variables()
                            .is_subset(&ids.iter().copied().collect())
                    })
            })
    }
}

impl Form {
    fn is_valid(&self) -> bool {
        let mut ids = HashSet::new();
        count(&self.fields, 1, 8)
            && self.fields.iter().all(|field| {
                identifier(&field.id)
                    && ids.insert(field.id.as_str())
                    && text(&field.label, 80)
                    && optional(&field.placeholder, 120)
                    && match &field.options {
                        Some(options) => {
                            count(options, 2, 12) && options.iter().all(|option| text(option, 80))
                        }
                        None => field.input != FieldKind::Select,
                    }
            })
            && optional(&self.submit_label, 40)
            && text(&self.prompt, 2000)
            && pieces(&self.prompt).into_iter().all(|piece| match piece {
                Piece::Field(name) => ids.contains(name),
                Piece::Text(_) => true,
            })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::Spec;

    fn accepts(value: Value) -> bool {
        Spec::parse(&value.to_string()).is_some()
    }

    #[test]
    fn accepts_every_component() {
        for block in [
            json!({"type":"chart","title":"Revenue","labels":["Q1","Q2"],"series":[{"name":"2026","values":[1,2.5]}]}),
            json!({"type":"stats","items":[{"label":"Users","value":1200,"change":"+4%","sentiment":"positive"}]}),
            json!({"type":"checklist","items":[{"label":"Pack","checked":true},{"label":"Go"}]}),
            json!({"type":"actions","items":[{"label":"More","prompt":"Tell me more"},{"label":"Site","url":"https://deniai.app"}]}),
            json!({"type":"calculator","inputs":[{"id":"bill","label":"Bill","value":80,"control":"slider","min":0,"max":200}],
                "outputs":[{"label":"Tip","formula":"bill * 0.2","format":"currency","currency":"USD","highlight":true}]}),
            json!({"type":"timeline","items":[{"title":"Start","status":"done"},{"title":"End"}]}),
            json!({"type":"comparison","columns":[{"name":"A"},{"name":"B","highlight":true}],"rows":[{"label":"Fast","values":[true,null]}]}),
            json!({"type":"table","columns":["Name","Size"],"rows":[["a",1],["b",null]]}),
            json!({"type":"cards","items":[{"title":"Kyoto","badge":"New","url":"https://example.com"}]}),
            json!({"type":"tabs","tabs":[{"label":"npm","content":"`npm i`"},{"label":"pnpm","content":"`pnpm i`"}]}),
            json!({"type":"form","fields":[{"id":"city","label":"City","required":true}],"prompt":"Plan a trip to {city}"}),
            json!({"type":"quiz","questions":[{"question":"2+2?","choices":["3","4"],"answer":1}]}),
        ] {
            assert!(accepts(block.clone()), "{block}");
        }
    }

    #[test]
    fn rejects_what_does_not_add_up() {
        for block in [
            json!({"type":"unknown"}),
            json!({"type":"chart","labels":["a","b"],"series":[{"name":"x","values":[1]}]}),
            json!({"type":"chart","kind":"pie","labels":["a"],"series":[{"name":"x","values":[-1]}]}),
            json!({"type":"stats","items":[{"label":"Up","value":true}]}),
            json!({"type":"actions","items":[{"label":"Two","prompt":"a","copy":"b"}]}),
            json!({"type":"actions","items":[{"label":"Bad","url":"javascript:alert(1)"}]}),
            json!({"type":"calculator","inputs":[{"id":"a","label":"A","value":1}],"outputs":[{"label":"B","formula":"a + c"}]}),
            json!({"type":"calculator","inputs":[{"id":"a","label":"A","value":1,"control":"select"}],"outputs":[{"label":"B","formula":"a"}]}),
            json!({"type":"comparison","columns":[{"name":"A"},{"name":"B"}],"rows":[{"label":"x","values":[1]}]}),
            json!({"type":"table","columns":["A"],"rows":[["a","b"]]}),
            json!({"type":"form","fields":[{"id":"a","label":"A"}],"prompt":"{b}"}),
            json!({"type":"form","fields":[{"id":"a","label":"A"},{"id":"a","label":"A"}],"prompt":"{a}"}),
            json!({"type":"quiz","questions":[{"question":"?","choices":["a","b"],"answer":2}]}),
            json!({"type":"checklist","items":[]}),
            json!({"type":"checklist","items":[{"label":"  "}]}),
        ] {
            assert!(!accepts(block.clone()), "{block}");
        }
        assert!(Spec::parse("{\"type\":").is_none());
    }
}
