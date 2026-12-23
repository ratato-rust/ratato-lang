use crate::{
    ast::{ExprKind, Program, StmtKind},
    diagnostic::Diagnostic,
};
use std::collections::{HashMap, HashSet};
#[derive(Debug, Default, PartialEq)]
pub struct Layout {
    pub fields: HashSet<String>,
    pub overrides: HashMap<usize, usize>,
    pub methods: HashMap<String, usize>,
}
pub fn layouts(p: &Program) -> Result<Vec<Layout>, Diagnostic> {
    let mut result = vec![];
    for (i, class) in p.classes.iter().enumerate() {
        let span = p.functions[class.ctor].span;
        let mut chain = vec![];
        let mut next = Some(i);
        while let Some(index) = next {
            if chain.contains(&index) {
                return Err(Diagnostic::new(span, "E105", "цикл наследования"));
            }
            chain.push(index);
            next = match &p.classes[index].parent {
                Some(name) => Some(
                    p.classes
                        .iter()
                        .position(|c| {
                            (&c.name == name
                                && p.functions[c.ctor].span.source
                                    == p.functions[p.classes[index].ctor].span.source)
                                || p.links.get(&(
                                    p.functions[p.classes[index].ctor].span.source.0,
                                    name.clone(),
                                )) == Some(&c.ctor)
                        })
                        .ok_or_else(|| {
                            Diagnostic::new(span, "E100", "неизвестный родительский класс")
                        })?,
                ),
                None => None,
            }
        }
        let mut layout = Layout::default();
        for index in chain.into_iter().rev() {
            let c = &p.classes[index];
            let ctor = &p.functions[c.ctor];
            if let StmtKind::Return(Some(id)) = ctor.body[0].kind {
                if let ExprKind::New(_, _, fields) = &p.exprs[id].kind {
                    let mut names = HashSet::new();
                    for (name, _) in fields {
                        if !names.insert(name) {
                            return Err(Diagnostic::new(ctor.span, "E102", "повторное поле"));
                        }
                        layout.fields.insert(name.clone());
                    }
                }
            }
            for (name, f) in &c.methods {
                if let Some(old) = layout.methods.insert(name.clone(), *f) {
                    layout.overrides.insert(*f, old);
                    if p.functions[old].params.len() != p.functions[*f].params.len() {
                        return Err(Diagnostic::new(
                            p.functions[*f].span,
                            "E208",
                            "переопределение меняет число параметров",
                        ));
                    }
                }
            }
        }
        result.push(layout)
    }
    Ok(result)
}
