package limit

import (
	"sync"
	"time"
)

// Store counts each key's requests per window.
type Store interface {
	Get(key string, window time.Time) int
	Set(key string, window time.Time, count int)
	Delete(key string)
}

// Limiter allows Limit requests per Window per key, in
// a window that slides with the clock.
type Limiter struct {
	Limit  int
	Window time.Duration
	Now    func() time.Time

	mu    sync.Mutex
	store Store
}

// New returns a limiter that keeps its counts in s.
func New(n int, w time.Duration, s Store) *Limiter {
	return &Limiter{
		Limit:  n,
		Window: w,
		store:  s,
		Now:    time.Now,
	}
}

// Allow reports whether key may make a request now. It
// counts this window and the overlap of the one before.
func (l *Limiter) Allow(key string) bool {
	l.mu.Lock()
	defer l.mu.Unlock()

	now := l.Now()
	if l.used(key, now) >= float64(l.Limit) {
		return false
	}
	start := now.Truncate(l.Window)
	count := l.store.Get(key, start)
	l.store.Set(key, start, count+1)
	return true
}

// used estimates key's requests in the last Window.
func (l *Limiter) used(k string, t time.Time) float64 {
	start := t.Truncate(l.Window)
	prev := l.store.Get(k, start.Add(-l.Window))
	count := l.store.Get(k, start)
	left := 1 - float64(t.Sub(start))/float64(l.Window)
	return float64(prev)*left + float64(count)
}

// RetryAfter is how long until key's window resets.
func (l *Limiter) RetryAfter(k string) time.Duration {
	start := l.Now().Truncate(l.Window)
	return start.Add(l.Window).Sub(l.Now())
}

// Reset forgets every request key made.
func (l *Limiter) Reset(key string) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.store.Delete(key)
}
