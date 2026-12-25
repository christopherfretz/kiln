// The forms of template-reference-list-members-run.cpp. FN(f) is the head of a function,
// a template or not; `Elem q` starts as `first` and becomes `later`. No type depends on
// the template parameter, so each list is analyzed in the pattern.
FN(variable) { Elem q = first; Ref r = {{q}}; q = later; return r == first; }
FN(member) { Elem q = first; Agg a{{{q}}}; q = later; return a.r == first; }
FN(member_copy) { Elem q = first; Agg a = {{{q}}}; q = later; return a.r == first; }
FN(member_of_two) { Elem q = first; Two a = {{{q}}, 3}; q = later; return a.r == first; }
FN(nested) { Elem q = first; Outer o = {{{{q}}}, 3}; q = later; return o.a.r == first; }
FN(base) { Elem q = first; Derived d{{{{q}}}}; q = later; return d.r == first; }
FN(array_member) { Elem q = first; Array a{{{q}}}; q = later; return a.r[0] == first; }
FN(array_of) { Elem q = first; Agg a[2] = {{{{q}}}, {q}}; q = later; return a[0].r == first && a[1].r == later; }
FN(rvalue_member) { Elem q = first; Rvalue a{{{q}}}; q = later; return a.r == first; }
FN(temporary) { Elem q = first; return apart(&Agg{{{q}}}.r, &q); }
FN(new_member) { Elem q = first; return apart(&(new Agg{{{q}}})->r, &q); }
FN(returned) { Elem q = first; return apart(&HEAD(back)(q), &q); }
FN(returned_member) { Elem q = first; return apart(&HEAD(back_member)(q).r, &q); }
FN(default_member) { return apart(&HEAD(Default){}.r, &global); }
// Controls: designated, and one level, which binds to `q`.
FN(designated) { Elem q = first; Agg a{.r = {{q}}}; q = later; return a.r == first; }
FN(one_level) { Elem q = first; Agg a{{q}}; q = later; return a.r == later; }
