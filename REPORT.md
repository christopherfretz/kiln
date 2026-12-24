# WP-5832: non-dependent `__is_nothrow_*` inside a template, step 1

Base: main 074b58d6dbcc142e5b706fe46cc9e3a1d76e53d6. References: clang 22 and 19, g++ 14 and 16.1. x86_64. "1+2" is a throwaway experiment, not a proposed patch.

    struct X { X() noexcept; }; struct Z { X x; };
    template <class T> constexpr int v = __is_nothrow_constructible(Z) ? 1 : 2;
    int main() { return v<int>; }        // kiln 2, all references 1

## Cause
`exc_spec_needed` (except.rs:843) and `resolve_exc_for_type` (:831) do not compute an implicit exception specification while a template is being defined. The implicit member keeps a deferred specification,
and `decl_is_nothrow` (:573) counts that as throwing. The trait evaluator does not compute it either. Confirmed by a trace and by repairing it.

## Table
90 trait forms and 17 controls, 15 places plus "the same expression before the template", 94 class shapes, levels 22 and 19. Every differing row of C++23 with its shapes: table-cxx23.txt.

| | cells wrong only inside a template |
|---|---|
| C++23 | 27,716 of 321,856 |
| C++17 | 24,192 |
| C++14 | 20,720 |

All go one way: kiln says "can throw", the references "cannot". Affected: `__is_nothrow_constructible`, `_assignable`, `_convertible`, `_invocable`, and the controls `noexcept(a = b)`, `noexcept(delete p)`,
`requires { { a = b } noexcept; }` (these three: WP-5868).

## Faults in the dangerous direction, other causes, also outside templates (faults/, with results.txt)
| | program | package |
|---|---|---|
| a | `__is_nothrow_convertible(Z, Z)`, destructor can throw | WP-5832 |
| b | `__is_nothrow_constructible(Z[2])`, destructor can throw (g++ agrees with kiln) | WP-5832 |
| c | conversion function returning an abstract class | WP-5869 |
| d | `__has_trivial_assign` / `_move_assign` / `_move_constructor`: a const member of class type, or members copied by `X &` or `const volatile X &` | WP-5870 |
| e | an exception specification that needs itself | WP-5871 |

## Experiment
1: the trait is evaluated outside the template context. 2: the result's destructor counts, through arrays too. C++23, 32 shapes, 109,568 cells: 2,148 still differ from the references; the only rows wrong inside templates
alone are the three controls. No cell of the table is newly rejected or newly accepted.

## New errors with 1+2 (errors/: 22 programs; errors-in-place/: four ill-formed operands in eight places; errors-limits/)
Operands: h1 and h15 a `noexcept(U::nope)` one member deep, h9 a default member initializer one member deep, h8 the class's own default member initializer.

| place of the trait | main | 1+2, clang 22 and 19 | g++ 14 and 16.1 |
|---|---|---|---|
| variable template, never instantiated | accepts | reject | h8 accepted, others rejected |
| function template, never instantiated | accepts | reject | accept |
| `if constexpr` branch that is discarded, template instantiated | accepts | reject | accept |
| variable template, instantiated | accepts, value 2 | reject | h8 accepted with 2, others rejected |
| outside a template, or dependent operand | rejects | reject | h8 accepted with 2, others rejected |

Rules (current draft): the specification is needed once overload resolution selects the function ([except.spec]/13.1) or a defaulted function calls it (/13.6), a default constructor's depends on the default member
initializers (/7.3), and it is instantiated then ([temp.inst]/16). A failure there is not in the immediate context ([meta.unary.prop], notes on `is_constructible` and `is_assignable`): ill-formed.
In a template that is not instantiated, or in a discarded branch (each branch is a definition of its own, [temp.decls.general]/3, and is not instantiated, [stmt.if]/2), the construct does not depend on a template parameter,
so the program is ill-formed, NO DIAGNOSTIC REQUIRED ([temp.res.general]/6.1 and /6.7). Once instantiated the diagnostic is required.
