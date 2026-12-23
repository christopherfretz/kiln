def sub(p,a,b,n=1):
    s=open(p).read(); assert s.count(a)==n,(p,a[:70],s.count(a)); open(p,'w').write(s.replace(a,b))
S='crates/kiln_sema/src/'; A='crates/kiln_ast/src/'
# --- F2/F3/F5 wording
sub('spec/ast.md',"with its `constexpr`, its evaluation state and its static-initialization fact: a variable sema made for a computation of its own, which no statement, binding, capture or record names (§5.1; WP-5619). It stays as an implicit variable without an initializer |",
"with its `constexpr`, its evaluation state and its static-initialization fact (none is recorded for it later, §25.2): a variable sema made for a computation of its own, which no statement, binding, capture or record names, its odr-use records going with it (§5.1; WP-5619). It stays as a variable without an initializer; `DeclArena::var_is_synthesized` says that sema made it (not every one is implicit) |")
sub('spec/ast.md',"""     (`DeclArena::retire_init`, §2.4). It stays in the arena without an
     initializer, through every accessor, also when read back from a PCH
     and in a module importer. Retired are, of an expansion statement
""","""     (`DeclArena::retire_init`, §2.4). It stays in the arena without an
     initializer, through every accessor, also when read back from a PCH
     and in a module importer; `DeclArena::var_is_synthesized` says that
     sema made it. It has no odr-use record (`Ast::odr_use` answers as for
     a variable nothing names, §29.6) and no static-initialization fact
     (§25.2). Retired are, of an expansion statement
""")
sub('spec/ast.md',"""     variables that held its bindings; and every variable of a statement
     that failed. Retired""","""     variables that held its bindings; and every variable that sema made
     for a statement that failed (the for-range-declaration, which the
     source wrote, keeps its initializer). Retired""")
sub('spec/ast.md',"""     may be an implicit variable. Entries 3 to 5 carry the conversion to
     `bool` or to the type of `__iter`. The list""","""     may be an implicit variable. An entry that is a `!=` test carries its
     conversion to `bool`, entry 5 that to the type of `__iter`. The list""")
sub('spec/ast.md',"""     them; they are unwritten (§21). A
     variable they name is retired, `__range` and `__begin` excepted: an
     entry is the only place that names it.
""","""     them; they are unwritten (§21). An entry may name `__range`,
     `__begin` and, in entry 4 of `ComparedIter` when the statement has two
     or more elements, the `__iter` of element 1, which statements declare;
     every other variable an entry names has no initializer, and the list
     is the only place that names it.
""")
sub('spec/ast.md',"""     and no expression, capture, constant or written reference that such a
     walk reaches names a variable that sema made and no statement
     declares, the entries of a `count` list and of the
     `Ast::eval_loops` table excepted. `Ast::held_var_faults`
""","""     and no expression, capture, constant or written reference that such a
     walk reaches and no odr-use record names a variable that sema made and
     no statement declares, the entries of a `count` list and of the
     `Ast::eval_loops` table excepted. `Ast::held_var_faults`
""")
sub('spec/sema.md',"""  `__u` ([dcl.struct.bind]/7), and, when the statement fails, everything
  built for it. What""","""  `__u` ([dcl.struct.bind]/7), and, when the statement fails, every
  variable that sema made for it (the for-range-declaration, which the
  source wrote, keeps its initializer). Its odr-use records go too, with
  the uses that wait for the end of a full-expression
  (`Sema::forget_odr_uses`). What""")
sub('spec/sema.md',"""  So a function's initialized variables are all declared by
  its statements. Nothing reads the initializer afterwards: N is a number
  by then, the evaluator's compiled constants hold values, and no
  expression of the statement names the variable. Test:
""","""  So in a unit without errors a function's initialized variables are all
  declared by its statements. Nothing reads the initializer afterwards: N
  is a number by then, the evaluator's compiled constants hold values, and
  of the statement only the `count` list names the variable. Test:
""")
sub(A+'stmt.rs',"""    /// them again. The variables they name besides `__range` and
    /// `__begin` are retired
    /// ([`crate::decl::DeclArena::retire_init`]).
""","""    /// them again. An entry may name `__range`, `__begin` and, in entry 4
    /// of [`ExpansionCount::ComparedIter`] when the statement has two or
    /// more elements, the `__iter` of element 1, which statements declare;
    /// every other variable an entry names has no initializer
    /// ([`crate::decl::DeclArena::retire_init`]), and the list is the only
    /// place that names it.
""")
sub(A+'decl.rs',"""    /// ever cleared. It is for a variable sema made for a computation of
    /// its own and that no statement, binding, capture or record names.
    ///
""","""    /// ever cleared. It is for a variable sema made for a computation of
    /// its own and that no statement, binding, capture or record names; its
    /// odr-use records go apart ([`crate::odr_uses::OdrUses::forget`]).
    /// The variable stays, and [`DeclArena::var_is_synthesized`] says that
    /// sema made it.
    ///
""")
sub(A+'decl.rs',"""    /// Whether sema made variable `v`: it is implicit; or it is a local of
""","""    /// Whether sema made variable `v`, retired ([`DeclArena::retire_init`])
    /// or not: it is implicit; or it is a local of
""")
sub(A+'held.rs',"""    /// no reachable statement or lambda declares; and a use of a variable
    /// that sema made and none declares.""","""    /// no reachable statement or lambda declares; and a use of a variable
    /// that sema made and none declares, by an expression, a capture, a
    /// constant, a written reference or an odr-use record.""")
C='changelog.d/wp-5619.md'
sub(C,"""  binding declaration of an abandoned destructuring with its `__u`, and
  everything built for a statement that failed. A walk over a function's
  statements now finds every initialized variable of the function
  (`DeclArena::retire_init`, `DeclArena::var_is_synthesized`).
""","""  binding declaration of an abandoned destructuring with its `__u`, and
  every variable that sema made for a statement that failed (the
  for-range-declaration, which the source wrote, keeps its initializer).
  In a unit without errors a walk over a function's statements now finds
  every initialized variable of the function (`DeclArena::retire_init`,
  `DeclArena::var_is_synthesized`).
""")
sub(C,"""  compute the exception specification keep no initializer.
""","""  compute the exception specification keep no initializer.
- A variable that lost its initializer this way has no odr-use record
  (`Ast::odr_use` answered `Used` for some) and no static-initialization
  fact.
""")
sub('spec/harness.md',"environment"if False else "Every kiln++ the harness runs has `KILN_VERIFY_HELD_VARS=1` in its","Every kiln++ the harness runs has `KILN_VERIFY_HELD_VARS=1` in its")
# --- F6
R='xtask/src/test/runner.rs'
sub(R,"""    /// The environment of every kiln++ the harness runs: the LLVM tools
    /// under test, and the held-variable check (spec/ast.md §5.1), whose
    /// faults are errors, unless `KILN_VERIFY_HELD_VARS` is set already.
    fn kiln_env(&self, c: &mut Command) {
        c.env("KILN_LLVM_DIR", &self.cfg.llvm_dir);
        if std::env::var_os("KILN_VERIFY_HELD_VARS").is_none() {
            c.env("KILN_VERIFY_HELD_VARS", "1");
        }
    }
""","""    /// [`kiln_env`] of this run.
    pub(super) fn kiln_env(&self, c: &mut Command) {
        kiln_env(c, &self.cfg.llvm_dir, std::env::var_os(VERIFY_HELD_VARS).is_some());
    }
""")
