// [namespace.udir]/1 and [basic.lookup.unqual]: a new namespace can make
// a formerly unambiguous namespace-name ambiguous through a directive.
//@ expect: compile-fail
//@ diag: 12:17 error "reference to 'Shared' is ambiguous"
//@ diag: 8:11 note "candidate found by name lookup is 'Shared'"
//@ diag: 10:34 note "candidate found by name lookup is 'Additional::Shared'"
namespace Existing {}
namespace Shared {}
using namespace Existing; namespace Before { using namespace Shared; }
namespace Additional { namespace Shared {} }
using namespace Additional;
using namespace Shared;
