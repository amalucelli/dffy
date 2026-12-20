package plan

import (
	"os"
	"path/filepath"
	"testing"
)

const good = `{
	"plans": {"free": {"limit": 100}, "team": {"limit": 1000}},
	"customers": {"key-1": {"name": "Acme", "plan": "team"}}
}`

func write(t *testing.T, path, text string) {
	t.Helper()
	if err := os.WriteFile(path, []byte(text), 0o600); err != nil {
		t.Fatal(err)
	}
}

func TestFindsACustomersPlan(t *testing.T) {
	path := filepath.Join(t.TempDir(), "plans.json")
	write(t, path, good)
	book, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	who, p, ok := book.Find("key-1")
	if !ok || who.Name != "Acme" || p.Limit != 1000 {
		t.Fatalf("got %v, %v, %v", who, p, ok)
	}
	if _, _, ok := book.Find("key-2"); ok {
		t.Fatal("found a key that nobody has")
	}
}

func TestABadEditKeepsTheOldPlans(t *testing.T) {
	path := filepath.Join(t.TempDir(), "plans.json")
	write(t, path, good)
	book, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	write(t, path, `{"plans": {"team": {"limit": 5}}}`)
	if err := book.Reload(); err == nil {
		t.Fatal("took a file without a free plan")
	}
	if got := book.Free().Limit; got != 100 {
		t.Fatalf("the free limit is %d, want 100", got)
	}
}

func TestAPlanNeedsALimit(t *testing.T) {
	path := filepath.Join(t.TempDir(), "plans.json")
	write(t, path, `{"plans": {"free": {"limits": 100}}}`)
	if _, err := Open(path); err == nil {
		t.Fatal("took a plan without a limit")
	}
}
