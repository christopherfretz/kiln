// PCH round-trip for WP-3888: coroutine template defined in a precompiled
// header keeps its definition-context `operator co_await` set, so a late
// deleted non-ADL `lib::operator co_await` declared in the consumer does NOT
// shadow `::operator co_await` from the header.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ pch: Inputs/coro-suspend-two-phase.h
namespace lib {
Never operator co_await(pre_ns::PreTok) = delete;
}
void use() { lib::f1(pre_ns::PreTok{}); }
