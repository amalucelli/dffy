package limit

import (
	"testing"
	"time"

	"github.com/acme/limiter/store"
)

func fixedClock(t time.Time) func() time.Time {
	return func() time.Time { return t }
}

func TestTakeUpToLimit(t *testing.T) {
	l := New(time.Minute, store.NewMemory())
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 0, 30, 0, time.UTC))
	for want := 2; want >= 0; want-- {
		if left, ok := l.Take("a", 3); !ok || left != want {
			t.Fatalf("got %d left, %v, want %d", left, ok, want)
		}
	}
	if _, ok := l.Take("a", 3); ok {
		t.Fatal("the fourth request was allowed")
	}
}

func TestABiggerPlanCountsAtOnce(t *testing.T) {
	l := New(time.Hour, store.NewMemory())
	l.Take("a", 1)
	if _, ok := l.Take("a", 1); ok {
		t.Fatal("the second request was allowed")
	}
	if left, ok := l.Take("a", 10); !ok || left != 8 {
		t.Fatalf("got %d left, %v after the upgrade", left, ok)
	}
}

func TestBurstResets(t *testing.T) {
	l := New(time.Minute, store.NewMemory())
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 0, 59, 0, time.UTC))
	l.Take("a", 1)
	l.Now = fixedClock(time.Date(2026, 1, 1, 12, 1, 0, 0, time.UTC))
	if _, ok := l.Take("a", 1); !ok {
		t.Fatal("a new window still counted the old one")
	}
}

func TestKeysAreSeparate(t *testing.T) {
	l := New(time.Minute, store.NewMemory())
	l.Take("a", 1)
	if _, ok := l.Take("b", 1); !ok {
		t.Fatal("b was limited by a's requests")
	}
}
