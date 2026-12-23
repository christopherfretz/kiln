def s(f,a,b):
    x=open(f).read(); assert x.count(a)==1,(f,x.count(a)); open(f,'w').write(x.replace(a,b))
s('spec/sema.md','''- A glvalue of polymorphic class type is potentially evaluated
  (`typeid_expr`, sema-class.md §5.1); other operands are unevaluated.
''','''- A glvalue of polymorphic class type is potentially evaluated
  (`typeid_expr`, sema-class.md §5.8); other operands are unevaluated.
- The operand is parsed (or substituted) as an unevaluated operand, and
  only then is its type known. When it is evaluated, clang builds it again
  (`TransformToPotentiallyEvaluated`); kiln keeps the nodes and repeats
  what naming its variables and `this` does in an evaluated operand
  (`name_in_evaluated_typeid`, in the order written; WP-5656, WP-5658):
  - The definition of a variable template specialization or static data
    member is instantiated if it may be usable in constant expressions (a
    reference), else queued ([temp.inst]/4, /8). One that is only queued
    waits, in a template definition, for the instantiations that share the
    operand (`mark_shared_expr_referenced`), and in a default argument for
    a call that uses it (`queue_default_arg_uses`). A discarded statement
    instantiates only the first sort.
  - Enclosing lambdas capture the variable, structured binding or `this`
    ([expr.prim.lambda.capture]/7-8), an object too whose `typeid` is then
    a constant, so the closure has clang's layout.

  Nothing is repeated when the `typeid` is itself in an unevaluated
  operand (`sizeof(typeid(x))`): its names stay `non_odr_use_unevaluated`,
  and an evaluated `typeid` around it repeats those it evaluates.
''')
s('spec/sema.md','''  exception specifications when needed (WP-3984). Replay keeps the order
''','''  exception specifications when needed (WP-3984). What an instantiation
  made while the argument is built uses is the instantiation's, not the
  argument's (`SavedState::default_arg_uses`): `mk<int>` in the initializer
  of `vr<int>`, named by an argument no call uses, is defined because
  `vr<int>` is (WP-5656). Replay keeps the order
''')
open('changelog.d/wp-5656.md','w').write('''### Fixed

- `typeid` of a polymorphic variable template specialization or static data member of a class template instantiates the variable's definition. A reference was null at run time or undefined at link time, an object silently kept zeroed storage and its initializer never ran, and an initializer that is ill-formed for the arguments was accepted (WP-5656).
- A lambda captures the variables, structured bindings and `this` that the evaluated operand of a `typeid` in its body names. `[&] { return typeid(g(n)); }` failed with "reference to an unemitted local variable", and `[&] { return typeid(*this); }` compiled to a program that crashed (WP-5658).
- A function used only by the initializer of a variable template specialization or static data member that a default argument names, such as `mk<int>` for `void f(int *p = &vr<int>)` with `template<class T> int &vr = mk<T>();`, is defined even if no call uses the argument; the program did not link (WP-5656).
''')
