import { Alert, Card, CardContent, Heading, Text } from '@gears-frontx/ui-kit';
import type { ReactNode } from 'react';
import { t } from '../translation';
import styles from './app.module.css';
import { sampleProjects } from './plan-sample';

/** The Projects placeholder: nothing serves projects yet, so it lists sample ones and says so. */
export function ProjectsPage(): ReactNode {
  return (
    <>
      <Heading typography="display" render={<h1 />}>
        {t('Projects.Title')}
      </Heading>
      <Alert id="projects-sample" role="status">
        {t('Projects.Sample')}
      </Alert>
      <ul id="projects-list" className={styles.planList}>
        {sampleProjects.map((project) => (
          <li key={project.id}>
            <Card>
              <CardContent>
                <Heading typography="heading-1" render={<h2 />}>
                  {project.name}
                </Heading>
                <Text tone="muted">{project.summary}</Text>
              </CardContent>
            </Card>
          </li>
        ))}
      </ul>
    </>
  );
}
