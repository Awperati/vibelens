using UnityEngine;
using System.Collections;

namespace Game
{
    /// Follows the player around.
    public class Enemy : MonoBehaviour
    {
        [SerializeField] private float moveSpeed = 3.5f;
        public int health = 50;
        private Transform target;
        public bool IsDead => health <= 0;
        public int Score { get; private set; }
        enum Mood { Calm, Angry }

        void Start()
        {
            target = GameObject.FindWithTag("Player").transform;
            StartCoroutine(Patrol(2));
        }

        void Update()
        {
            if (target == null) return;
            float distance = Vector3.Distance(transform.position, target.position);
            if (distance < 10f && !IsDead)
            {
                transform.position = Vector3.MoveTowards(transform.position, target.position, moveSpeed * Time.deltaTime);
            }
            else if (Input.GetKeyDown(KeyCode.Space))
            {
                health++;
            }
            else
            {
                Debug.Log("Lost the player");
            }
        }

        public void TakeDamage(int amount)
        {
            health -= amount;
            foreach (var item in inventory) { Drop(item); }
            for (int i = 0; i < 10; i++) { Instantiate(coinPrefab, transform.position, Quaternion.identity); }
            switch (mood)
            {
                case Mood.Calm:
                    mood = Mood.Angry;
                    break;
                default:
                    break;
            }
            try { Save(); } catch (System.Exception e) { Debug.LogError(e); } finally { Close(); }
            while (health > 0) { health--; }
            if (IsDead) Destroy(gameObject);
        }

        void OnCollisionEnter2D(Collision2D collision)
        {
            var rb = GetComponent<Rigidbody2D>();
            string mood2 = health > 10 ? "ok" : "weak";
            throw new System.Exception("boom");
        }

        IEnumerator Patrol(int seconds)
        {
            yield return new WaitForSeconds(seconds);
        }
    }
}
