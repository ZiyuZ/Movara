import { useEffect } from 'react'
import { useMutation } from '@tanstack/react-query'
import type { ProjectInfo } from '@/generated'
import { exportProject, exportXodr } from '@/api/http'
import { markExported, useUnexported } from '@/store/exports'
import { notify, report } from '@/store/notices'
import { i18n } from '@/i18n'
import { demo } from '@/wasm/transport'

async function download({ project, xml }: { project: ProjectInfo; xml: boolean }) {
    const id = project.project_id
    const version = useUnexported.getState()[id]
    const result = xml ? await exportXodr(id) : null
    const blob = result
        ? new Blob([result.xml], { type: 'application/xml' })
        : await exportProject(id)
    const link = document.createElement('a')
    link.href = URL.createObjectURL(blob)
    link.download = project.name + (xml ? '.xodr' : '.movara.json')
    link.click()
    setTimeout(() => URL.revokeObjectURL(link.href), 10000)
    if (!xml) markExported(id, version)
    if (result?.warnings.length)
        notify('warning', i18n.t('Export warnings'), result.warnings.join(' '))
    else notify('success', i18n.t('Download started') + ' · ' + link.download)
}

export function useProjectFiles(project: ProjectInfo | undefined, pending: boolean, draft: boolean) {
    const edits = useUnexported()
    const exporting = useMutation({ mutationFn: download, onError: report })
    const blocked = pending || draft || exporting.isPending
    // Local projects remain on the server. The browser worker and uncommitted
    // editor drafts, on the other hand, are destroyed on navigation.
    const warn = draft || (demo && (pending || Object.keys(edits).length > 0))
    useEffect(() => {
        if (!warn) return
        function leaving(event: BeforeUnloadEvent) {
            event.preventDefault()
            event.returnValue = true
        }
        window.addEventListener('beforeunload', leaving)
        return () => window.removeEventListener('beforeunload', leaving)
    }, [warn])
    return {
        edits,
        blocked,
        download(xml = false) {
            if (!project?.editable || blocked || (xml && !project.driving_lanes)) return
            exporting.mutate({ project, xml })
        },
    }
}
