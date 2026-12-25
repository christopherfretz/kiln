// [module.context]/3: an instantiation in the importer of a template of the
// module's interface has the interface up to the private module fragment in its
// context: it finds a `g` declared there ([basic.lookup.argdep]/4.3), and not
// one that only a friend declaration in the fragment introduces (WP-6408).
//@ expect: compile-ok
//@ std: c++20
//@ module: pvfr=Inputs/friend-class.cppm
import pvfr;

static_assert(!Calls<hidden::E>);
static_assert(!Calls<base::D>);
static_assert(Calls<inst::E<int>>);
int n = call(inst::make());

// Declared in the interface.
static_assert(Calls<declared::E>);
static_assert(Calls<nested::O::I>);
static_assert(Calls<argument::B<argument::E>>);
static_assert(Calls<tmpl::E<int>>);
