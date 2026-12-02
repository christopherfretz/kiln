// BMI round-trip for WP-3888: coroutine template defined in a module keeps its
// definition-context `operator co_await` set, so a late deleted non-ADL
// `lib::operator co_await` declared in the importer does NOT shadow
// `::operator co_await` from the module.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ module: coro_suspend_tp=Inputs/coro-suspend-two-phase.cppm
import coro_suspend_tp;
namespace lib {
Never operator co_await(pre_ns::PreTok) = delete;
}
void use() { lib::f1(pre_ns::PreTok{}); }
